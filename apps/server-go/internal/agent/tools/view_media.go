package tools

import (
	"bytes"
	"context"
	"fmt"
	"image/png"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/gen2brain/folio/pdf"

	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
)

const (
	viewMaxFrames         = 64
	viewMaxTranscribeSecs = 1800
	viewTranscribeChunk   = 4 << 20
	viewTextLimit         = 200_000
	nativePdfLimit        = 50 << 20
	nativeFileLimit       = 20 << 20
)

// Transcriber turns audio bytes into text. The STT client satisfies it;
// nil disables transcription and leaves a clear note in the result.
type Transcriber interface {
	Transcribe(ctx context.Context, audio []byte, contentType string) (string, error)
}

// ViewMediaOptions binds viewMedia to one run's cwd and image delivery.
type ViewMediaOptions struct {
	Cwd                string
	CanSeeImages       bool
	Describer          ImageDescriber
	RunModel           string
	VisionModel        string
	Transcriber        Transcriber
	SupportsPdfInput   bool
	SupportsAudioInput bool
	SupportsVideoInput bool
}

type viewMediaCrop struct {
	X      int `json:"x,omitempty" jsonschema:"description=Left edge in source pixels."`
	Y      int `json:"y,omitempty" jsonschema:"description=Top edge in source pixels."`
	Width  int `json:"width" jsonschema:"required,description=Crop width in source pixels."`
	Height int `json:"height" jsonschema:"required,description=Crop height in source pixels."`
}

type viewMediaInput struct {
	Path         string         `json:"path" jsonschema:"required,description=Workspace media path or file:// URL to inspect."`
	Objective    string         `json:"objective,omitempty" jsonschema:"description=What the model should look or listen for."`
	StartSeconds float64        `json:"startSeconds,omitempty" jsonschema:"description=Start of the media window in seconds."`
	EndSeconds   float64        `json:"endSeconds,omitempty" jsonschema:"description=End of the media window in seconds."`
	Fps          float64        `json:"fps,omitempty" jsonschema:"description=Video frames per second, capped at 64 frames per call."`
	Crop         *viewMediaCrop `json:"crop,omitempty" jsonschema:"description=Source-pixel crop applied to each video frame."`
	Page         int            `json:"page,omitempty" jsonschema:"description=First PDF page to render, 1-based."`
	Pages        int            `json:"pages,omitempty" jsonschema:"description=Number of PDF pages to render, capped at eight."`
}

// ViewMedia is the unbound default instance used by DefaultTools().
var ViewMedia = NewViewMediaTool(ViewMediaOptions{})

func NewViewMediaTool(opts ViewMediaOptions) Tool {
	return NewTool(
		"viewMedia",
		"Inspect a media file so you can answer questions about it. Images become viewable image parts. PDFs, audio, and video are sent natively when the active model accepts them; otherwise PDFs yield text and optional page images, audio is transcribed, and video yields sampled frames with an optional time range or crop. The user does not see inspected media; call showMedia to display it when it matters.",
		TierRead,
		func(ctx context.Context, in viewMediaInput) (any, error) {
			return viewMediaExecute(ctx, opts, in)
		},
	)
}

func viewMediaExecute(ctx context.Context, opts ViewMediaOptions, in viewMediaInput) (any, error) {
	target, err := resolveMediaTarget(opts.Cwd, in.Path)
	if err != nil {
		return nil, err
	}
	parts := make([]any, 0, 4)
	if focus := strings.TrimSpace(in.Objective); focus != "" {
		parts = append(parts, mediaText("Viewing objective: "+truncateMediaText(focus, 2000)))
	}
	if native, ok := nativeMediaParts(opts, target); ok {
		return append(parts, native...), nil
	}

	switch target.kind {
	case mediaKindImage:
		imageParts, err := viewImage(opts, target)
		if err != nil {
			return nil, err
		}
		parts = append(parts, imageParts...)
	case mediaKindPdf:
		parts = append(parts, viewPdf(ctx, target, in)...)
	case mediaKindAudio:
		parts = append(parts, viewAudio(ctx, opts, target, in)...)
	case mediaKindVideo:
		parts = append(parts, viewVideo(ctx, opts, target, in)...)
	default:
		return nil, NewToolError("unsupported media type %q", target.mime)
	}
	return parts, nil
}

func nativeMediaParts(opts ViewMediaOptions, target mediaTarget) ([]any, bool) {
	if target.remote {
		return nil, false
	}
	var limit int
	switch target.kind {
	case mediaKindPdf:
		if !opts.SupportsPdfInput {
			return nil, false
		}
		limit = nativePdfLimit
	case mediaKindAudio:
		if !opts.SupportsAudioInput {
			return nil, false
		}
		limit = nativeFileLimit
	case mediaKindVideo:
		if !opts.SupportsVideoInput {
			return nil, false
		}
		limit = nativeFileLimit
	default:
		return nil, false
	}
	data, ok := readFileWithinLimit(target.target, limit)
	if !ok {
		return nil, false
	}
	return []any{
		nativeFilePart(data, target.mime, target.label),
		mediaText(fmt.Sprintf("Native %s file supplied for inspection.", target.kind)),
	}, true
}

func viewImage(opts ViewMediaOptions, target mediaTarget) ([]any, error) {
	body := target.body
	if len(body) == 0 {
		if target.remote {
			fetched, err := fetchRemoteBytes(target.target, maxStoredMediaBytes)
			if err != nil {
				return nil, err
			}
			body = fetched
		} else {
			data, err := os.ReadFile(target.target)
			if err != nil {
				return nil, NewToolError("cannot read %s: %v", target.label, err)
			}
			if len(data) > maxStoredMediaBytes {
				return nil, NewToolError("%s is over the %d byte image limit", target.label, maxStoredMediaBytes)
			}
			body = data
		}
	}
	if !imageutil.SupportedMIMEs[imageutil.NormalizeProviderMime(target.mime)] {
		return nil, NewToolError("%s uses %s, which cannot be passed to a model", target.label, target.mime)
	}
	payload, err := imageutil.Fit(body, target.mime)
	if err != nil {
		return nil, NewToolError("cannot prepare %s: %v", target.label, err)
	}
	line := imageTextLine(target.label, payload)
	if opts.CanSeeImages {
		return []any{imagePart(payload.Mime, payload.Data), mediaText(line)}, nil
	}
	if opts.Describer != nil {
		if desc, err := opts.Describer.Describe(context.Background(), payload.Mime, payload.Data, target.label); err == nil && strings.TrimSpace(desc) != "" {
			return []any{mediaText(desc)}, nil
		}
	}
	return []any{mediaText(placeholderImageText(target.label, payload, opts.RunModel, ""))}, nil
}

func viewPdf(ctx context.Context, target mediaTarget, in viewMediaInput) []any {
	if target.remote {
		return []any{mediaText("PDF text extraction needs a workspace path. Download the file first.")}
	}
	doc, err := pdf.Open(target.target)
	if err != nil {
		return []any{mediaText(fmt.Sprintf("PDF %s. Could not open document: %v", target.label, err))}
	}
	defer doc.Close()

	pageCount := doc.NumPages()
	parts := []any{mediaText(fmt.Sprintf("PDF %s, %d page(s).", target.label, pageCount))}

	var text strings.Builder
	for pageIndex := 0; pageIndex < pageCount; pageIndex++ {
		if ctx.Err() != nil || text.Len() > viewTextLimit {
			break
		}
		page, pageErr := doc.Page(pageIndex)
		if pageErr != nil {
			continue
		}
		pageText, pageErr := page.Text()
		if pageErr != nil {
			continue
		}
		text.WriteString(pageText)
		text.WriteString("\n")
	}
	extracted := strings.TrimSpace(text.String())
	if extracted == "" {
		extracted = "(No extractable text found.)"
	}
	parts = append(parts, mediaText(truncateMediaText(extracted, viewTextLimit)))

	if in.Pages <= 0 || pageCount == 0 {
		return parts
	}
	if in.Pages > 8 {
		in.Pages = 8
	}
	first := in.Page
	if first <= 0 {
		first = 1
	}
	if first > pageCount {
		first = pageCount
	}
	last := first + in.Pages - 1
	if last > pageCount {
		last = pageCount
	}
	rendered := 0
	for pageIndex := first - 1; pageIndex < last; pageIndex++ {
		if ctx.Err() != nil {
			break
		}
		page, pageErr := doc.Page(pageIndex)
		if pageErr != nil {
			continue
		}
		img, pageErr := page.ImageDPI(100)
		if pageErr != nil {
			continue
		}
		var encoded bytes.Buffer
		if pageErr := png.Encode(&encoded, img); pageErr != nil {
			continue
		}
		payload, pageErr := imageutil.Fit(encoded.Bytes(), "image/png")
		if pageErr != nil {
			continue
		}
		parts = append(parts, imagePart(payload.Mime, payload.Data), mediaText(fmt.Sprintf("PDF page %d image.", pageIndex+1)))
		rendered++
	}
	parts = append(parts, mediaText(fmt.Sprintf("Rendered %d PDF page(s) from page %d.", rendered, first)))
	return parts
}

func viewAudio(ctx context.Context, opts ViewMediaOptions, target mediaTarget, in viewMediaInput) []any {
	if target.remote {
		return []any{mediaText("Audio transcription needs a workspace path. Download the file first.")}
	}
	audio, err := extractMediaAudio(ctx, target.target, in.StartSeconds, in.EndSeconds)
	if err != nil {
		return []any{mediaText(fmt.Sprintf("Audio %s. Could not decode audio: %v", target.label, err))}
	}
	parts := []any{mediaText(fmt.Sprintf("Audio %s.", target.label))}
	parts = append(parts, transcribeAudio(ctx, opts, audio, in.StartSeconds, in.EndSeconds)...)
	return parts
}

func viewVideo(ctx context.Context, opts ViewMediaOptions, target mediaTarget, in viewMediaInput) []any {
	if target.remote {
		return []any{mediaText("Video inspection needs a workspace path. Download the file first.")}
	}
	duration := probeMediaDuration(ctx, target.target)
	start, end := in.StartSeconds, in.EndSeconds
	if end <= 0 {
		end = duration
	}
	if end <= 0 {
		end = viewMaxTranscribeSecs
	}
	if end-start > viewMaxTranscribeSecs {
		end = start + viewMaxTranscribeSecs
	}
	if end < start {
		end = start
	}
	fps := in.Fps
	if fps <= 0 {
		fps = 1
	}
	if start == 0 && end == duration && duration > 0 && fps > viewMaxFrames/duration {
		fps = viewMaxFrames / duration
	}
	if fps <= 0 {
		fps = 1
	}
	parts := []any{mediaText(fmt.Sprintf("Video %s, duration %.1fs. Frames %.1f-%.1f at %.3f fps.", target.label, duration, start, end, fps))}
	frames, err := extractMediaFrames(ctx, target.target, start, end, fps, in.Crop)
	if err != nil {
		parts = append(parts, mediaText("Frame extraction unavailable: "+err.Error()))
	} else {
		for _, frame := range frames {
			payload, fitErr := imageutil.Fit(frame, "image/png")
			if fitErr != nil {
				continue
			}
			parts = append(parts, imagePart(payload.Mime, payload.Data), mediaText("Video frame."))
		}
		parts = append(parts, mediaText(fmt.Sprintf("Sampled %d frame(s).", len(frames))))
	}
	audio, audioErr := extractMediaAudio(ctx, target.target, start, end)
	if audioErr != nil {
		parts = append(parts, mediaText("Audio track unavailable: "+audioErr.Error()))
	} else {
		parts = append(parts, transcribeAudio(ctx, opts, audio, start, end)...)
	}
	return parts
}

func extractMediaFrames(ctx context.Context, path string, start, end, fps float64, crop *viewMediaCrop) ([][]byte, error) {
	if fps <= 0 {
		fps = 1
	}
	if fps*maxFloat(end-start, 1) > viewMaxFrames {
		fps = viewMaxFrames / maxFloat(end-start, 1)
	}
	dir, err := os.MkdirTemp("", "console-media-frames-")
	if err != nil {
		return nil, err
	}
	defer os.RemoveAll(dir)

	args := []string{"-v", "error"}
	if start > 0 {
		args = append(args, "-ss", formatMediaSeconds(start))
	}
	args = append(args, "-i", path)
	if end > start {
		args = append(args, "-t", formatMediaSeconds(end-start))
	}
	filter := fmt.Sprintf("fps=%.6f", fps)
	if crop != nil && crop.Width > 0 && crop.Height > 0 {
		filter = fmt.Sprintf("crop=%d:%d:%d:%d,%s", crop.Width, crop.Height, maxInt(crop.X, 0), maxInt(crop.Y, 0), filter)
	}
	args = append(args, "-vf", filter, "-frames:v", strconv.Itoa(viewMaxFrames), "-y", filepath.Join(dir, "frame-%04d.png"))
	if _, err := runMediaCommand(ctx, 3*time.Minute, "ffmpeg", args...); err != nil {
		return nil, err
	}
	entries, err := os.ReadDir(dir)
	if err != nil {
		return nil, err
	}
	names := make([]string, 0, len(entries))
	for _, entry := range entries {
		if !entry.IsDir() && strings.HasSuffix(strings.ToLower(entry.Name()), ".png") {
			names = append(names, entry.Name())
		}
	}
	sort.Strings(names)
	frames := make([][]byte, 0, len(names))
	for _, name := range names {
		data, err := os.ReadFile(filepath.Join(dir, name))
		if err == nil {
			frames = append(frames, data)
		}
	}
	return frames, nil
}

func extractMediaAudio(ctx context.Context, path string, start, end float64) ([]byte, error) {
	args := []string{"-v", "error"}
	if start > 0 {
		args = append(args, "-ss", formatMediaSeconds(start))
	}
	args = append(args, "-i", path)
	if end > start {
		args = append(args, "-t", formatMediaSeconds(end-start))
	}
	args = append(args, "-vn", "-ac", "1", "-ar", "16000", "-f", "mp3", "pipe:1")
	return runMediaCommand(ctx, 3*time.Minute, "ffmpeg", args...)
}

func transcribeAudio(ctx context.Context, opts ViewMediaOptions, audio []byte, start, end float64) []any {
	if opts.Transcriber == nil {
		return []any{mediaText("Transcript unavailable: speech-to-text is not configured.")}
	}
	if len(audio) == 0 {
		return []any{mediaText("Transcript unavailable: the media has no decodable audio track.")}
	}
	parts := make([]any, 0, 4)
	span := maxFloat(end-start, 0)
	for offset := 0; offset < len(audio); offset += viewTranscribeChunk {
		stop := minInt(offset+viewTranscribeChunk, len(audio))
		text, err := opts.Transcriber.Transcribe(ctx, audio[offset:stop], "audio/mpeg")
		if err != nil {
			parts = append(parts, mediaText("Transcript segment failed: "+err.Error()))
			continue
		}
		at := start
		if span > 0 {
			at += span * float64(offset) / float64(len(audio))
		}
		parts = append(parts, mediaText(fmt.Sprintf("[%s] %s", formatMediaClock(at), strings.TrimSpace(text))))
	}
	return parts
}

func probeMediaDuration(ctx context.Context, path string) float64 {
	out, err := runMediaCommand(ctx, 30*time.Second, "ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "default=noprint_wrappers=1:nokey=1", path)
	if err != nil {
		return 0
	}
	seconds, err := strconv.ParseFloat(strings.TrimSpace(string(out)), 64)
	if err != nil || seconds < 0 {
		return 0
	}
	return seconds
}

func fetchRemoteBytes(rawURL string, limit int) ([]byte, error) {
	client := &http.Client{Timeout: 60 * time.Second}
	req, err := http.NewRequest(http.MethodGet, rawURL, nil)
	if err != nil {
		return nil, NewToolError("invalid media URL: %v", err)
	}
	resp, err := client.Do(req)
	if err != nil {
		return nil, NewToolError("cannot download media: %v", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return nil, NewToolError("media download returned HTTP %d", resp.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, int64(limit)+1))
	if err != nil {
		return nil, NewToolError("cannot download media: %v", err)
	}
	if len(body) > limit {
		return nil, NewToolError("remote media is over the %d byte download limit", limit)
	}
	return body, nil
}

func formatMediaSeconds(value float64) string {
	return strconv.FormatFloat(maxFloat(value, 0), 'f', 3, 64)
}

func formatMediaClock(value float64) string {
	total := int(maxFloat(value, 0))
	return fmt.Sprintf("%02d:%02d", total/60, total%60)
}

func maxFloat(a, b float64) float64 {
	if a > b {
		return a
	}
	return b
}

func maxInt(a, b int) int {
	if a > b {
		return a
	}
	return b
}

func minInt(a, b int) int {
	if a < b {
		return a
	}
	return b
}
