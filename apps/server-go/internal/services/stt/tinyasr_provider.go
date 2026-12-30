package stt

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"math"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/tinyasr"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
	"github.com/MoeForge/moego/json"
)

// TinyASR runs on this server: the shared library ships with the server
// install (fetch-tinyasr-lib.sh, like fff) and the English model pack is
// installed from Settings -> Integrations. No key is stored for it; its
// "account" is just the active-provider choice. Download state lives on
// the account status so clients can show it while the model arrives.

// TinyASRModel names what the status reports as the model. The upstream
// pack covers English plus es/it/pt; v1 pins English (one language per
// recognition, and TinyASR never guesses).
const TinyASRModel = "tinyasr (en)"

const tinyASRLang = "en"

// tinyASRFiles are the model pack, downloaded gzipped from Hugging Face
// and stored gunzipped beside the library's load calls.
var tinyASRFiles = []struct{ Remote, Local string }{
	{"en-es-it-pt.tzf.gz", "en-es-it-pt.tzf"},
	{"silero_vad.onnx.gz", "silero_vad.onnx"},
	{"tinypar.tpar.gz", "tinypar.tpar"},
}

// TinyASRBaseURL is the Hugging Face repo root. A var so tests can point
// it at an httptest server; production code never assigns it.
var TinyASRBaseURL = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models"

// TinyASRModelDir is where the downloaded pack lives.
func TinyASRModelDir() string {
	if override := os.Getenv("CONSOLE_TINYASR_MODEL_DIR"); override != "" {
		return override
	}
	return filepath.Join(utils.ConsoleStorageDir(), "tinyasr")
}

func tinyASRPaths() (asr, vad, para string) {
	dir := TinyASRModelDir()
	return filepath.Join(dir, "en-es-it-pt.tzf"), filepath.Join(dir, "silero_vad.onnx"), filepath.Join(dir, "tinypar.tpar")
}

// TinyASRInstalled reports whether the model pack is fully on disk.
func TinyASRInstalled() bool {
	asr, vad, para := tinyASRPaths()
	for _, p := range []string{asr, vad, para} {
		info, err := os.Stat(p)
		if err != nil || info.IsDir() || info.Size() == 0 {
			return false
		}
	}
	return true
}

// TinyASRDownload is the live download state reported to clients.
type TinyASRDownload struct {
	State   string
	Percent int
	Error   string
}

var tinyASRDownloadState = struct {
	sync.Mutex
	state   TinyASRDownload
	running bool
}{state: TinyASRDownload{State: "idle"}}

// TinyASRDownloadStatus is the current download state ("idle",
// "downloading", "ready" or "error").
func TinyASRDownloadStatus() TinyASRDownload {
	tinyASRDownloadState.Lock()
	defer tinyASRDownloadState.Unlock()
	return tinyASRDownloadState.state
}

func setTinyASRDownload(state string, percent int, errText string) {
	tinyASRDownloadState.Lock()
	tinyASRDownloadState.state = TinyASRDownload{State: state, Percent: percent, Error: errText}
	tinyASRDownloadState.Unlock()
}

// ErrTinyASRNotReady marks "chosen but not usable yet" (no library or no
// model). Status reports Configured=false in this state so clients mute
// the mic; transcription itself never falls back to a cloud provider.
var ErrTinyASRNotReady = errors.New("tinyasr is not ready yet; install its model from Settings → Integrations")

// EnsureTinyASR starts the model download in the background when the pack
// is missing and no download is already running. Installing from the
// Integrations page runs the same download synchronously; this is the
// "just select the provider" path.
func EnsureTinyASR(logger func(string)) {
	if TinyASRInstalled() {
		return
	}
	tinyASRDownloadState.Lock()
	if tinyASRDownloadState.running {
		tinyASRDownloadState.Unlock()
		return
	}
	tinyASRDownloadState.running = true
	tinyASRDownloadState.state = TinyASRDownload{State: "downloading"}
	tinyASRDownloadState.Unlock()
	go func() {
		// InstallTinyASRModel owns the running flag from here.
		logf := func(format string, args ...any) {
			if logger != nil {
				logger(fmt.Sprintf(format, args...))
			}
		}
		if err := InstallTinyASRModel(context.Background(), logf); err != nil {
			logf("tinyasr model download failed: %v", err)
			setTinyASRDownload("error", 0, err.Error())
			return
		}
		setTinyASRDownload("ready", 100, "")
	}()
}

// InstallTinyASRModel downloads any missing pack files, gunzipping each
// into place via temp-file-and-rename. Desired files already present are
// skipped, so re-running after a partial failure only fetches the rest.
// It reports progress through the shared download state.
func InstallTinyASRModel(ctx context.Context, logf func(string, ...any)) error {
	if logf == nil {
		logf = func(string, ...any) {}
	}
	// The sync (Integrations) and background (select-provider) installs
	// share this state: the second caller waits for the first instead of
	// downloading the same files twice.
	for {
		tinyASRDownloadState.Lock()
		running := tinyASRDownloadState.running
		tinyASRDownloadState.Unlock()
		if !running {
			break
		}
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(500 * time.Millisecond):
		}
	}
	tinyASRDownloadState.Lock()
	tinyASRDownloadState.running = true
	tinyASRDownloadState.Unlock()
	defer func() {
		tinyASRDownloadState.Lock()
		tinyASRDownloadState.running = false
		tinyASRDownloadState.Unlock()
	}()
	dir := TinyASRModelDir()
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	total := len(tinyASRFiles)
	for i, f := range tinyASRFiles {
		dest := filepath.Join(dir, f.Local)
		if info, err := os.Stat(dest); err == nil && !info.IsDir() && info.Size() > 0 {
			setTinyASRDownload("downloading", (i+1)*100/total, "")
			continue
		}
		setTinyASRDownload("downloading", i*100/total, "")
		if err := downloadTinyASRFile(ctx, TinyASRBaseURL+"/"+f.Remote, dest, func(pct int) {
			setTinyASRDownload("downloading", i*100/total+pct/total, "")
		}); err != nil {
			logf("%s: %v", f.Remote, err)
			return fmt.Errorf("download %s failed: %w", f.Remote, err)
		}
	}
	if !TinyASRInstalled() {
		return errors.New("tinyasr model files are incomplete after download")
	}
	setTinyASRDownload("ready", 100, "")
	return nil
}

func downloadTinyASRFile(ctx context.Context, url, dest string, progress func(int)) error {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return err
	}
	req.Header.Set("User-Agent", "console-agent")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return fmt.Errorf("download failed: %w", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("download failed (%d): %s", resp.StatusCode, url)
	}
	gz, err := gzip.NewReader(resp.Body)
	if err != nil {
		return fmt.Errorf("unreadable model download: %w", err)
	}
	defer gz.Close()
	if err := os.MkdirAll(filepath.Dir(dest), 0o755); err != nil {
		return err
	}
	tmp := fmt.Sprintf("%s.new-%d", dest, os.Getpid())
	out, err := os.OpenFile(tmp, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o644)
	if err != nil {
		return err
	}
	total := resp.ContentLength
	var written int64
	buf := make([]byte, 256<<10)
	for {
		n, rerr := gz.Read(buf)
		if n > 0 {
			if _, werr := out.Write(buf[:n]); werr != nil {
				_ = out.Close()
				_ = os.Remove(tmp)
				return fmt.Errorf("write model failed: %w", werr)
			}
			written += int64(n)
			if progress != nil && total > 0 {
				pct := int(written * 100 / total)
				if pct > 100 {
					pct = 100
				}
				progress(pct)
			}
		}
		if rerr == io.EOF {
			break
		}
		if rerr != nil {
			_ = out.Close()
			_ = os.Remove(tmp)
			return fmt.Errorf("download failed: %w", rerr)
		}
	}
	if err := out.Close(); err != nil {
		_ = os.Remove(tmp)
		return err
	}
	if written == 0 {
		_ = os.Remove(tmp)
		return errors.New("downloaded model file is empty")
	}
	return os.Rename(tmp, dest)
}

var (
	tinyASRModelsMu sync.Mutex
	tinyASRModels   *tinyasr.Models
)

// loadTinyASRModels caches a successful load only: a not-ready result
// (library or model missing) is retried on the next dictation, so a model
// that finishes downloading mid-session starts working without a restart.
func loadTinyASRModels() (*tinyasr.Models, error) {
	tinyASRModelsMu.Lock()
	defer tinyASRModelsMu.Unlock()
	if tinyASRModels != nil {
		return tinyASRModels, nil
	}
	if !tinyasr.Available() {
		EnsureTinyASR(nil)
		return nil, fmt.Errorf("%w: speech library is not installed; run make install or console upgrade", ErrTinyASRNotReady)
	}
	if !TinyASRInstalled() {
		EnsureTinyASR(nil)
		return nil, ErrTinyASRNotReady
	}
	asr, vad, para := tinyASRPaths()
	m, err := tinyasr.LoadModels(asr, vad)
	if err != nil {
		return nil, fmt.Errorf("%w: %v", ErrTinyASRNotReady, err)
	}
	m.SetParaFile(para)
	threads := runtime.NumCPU()
	if threads > 4 {
		threads = 4
	}
	if threads < 1 {
		threads = 1
	}
	m.SetThreads(uint32(threads))
	tinyASRModels = m
	return m, nil
}

// transcribeTinyASR decodes the uploaded clip to 16 kHz mono PCM with
// ffmpeg — which the server already shells out to for viewMedia — and runs
// the batch file transcription, collecting the pieces' text.
func transcribeTinyASR(ctx context.Context, audio []byte) (string, error) {
	m, err := loadTinyASRModels()
	if err != nil {
		return "", err
	}
	pcm16, err := decodeToPCM16k(ctx, audio)
	if err != nil {
		return "", fmt.Errorf("decode audio failed: %w", err)
	}
	if len(pcm16) == 0 {
		return "", errors.New("decoded audio is empty")
	}
	f, err := m.NewFile(tinyASRLang, 4)
	if err != nil {
		return "", err
	}
	defer f.Close()
	const chunk = 16000
	var sb strings.Builder
	for off := 0; off < len(pcm16); off += chunk {
		end := off + chunk
		if end > len(pcm16) {
			end = len(pcm16)
		}
		f.Push(pcm16[off:end])
		for {
			piece := f.Next()
			if piece == "" {
				break
			}
			collectTinyASRPiece(piece, &sb)
		}
	}
	f.Finish()
	for {
		piece := f.Next()
		if piece == "" {
			break
		}
		collectTinyASRPiece(piece, &sb)
	}
	return strings.TrimSpace(sb.String()), nil
}

// collectTinyASRPiece appends one piece's text. Pieces are JSON arrays of
// {"text", ...} objects (see tinyasr.h). Malformed pieces are skipped:
// one bad chunk must not fail a whole dictation.
func collectTinyASRPiece(piece string, sb *strings.Builder) {
	var items []struct {
		Text string `json:"text"`
	}
	if err := json.Unmarshal([]byte(piece), &items); err != nil {
		return
	}
	for _, item := range items {
		if item.Text != "" {
			sb.WriteString(item.Text)
			sb.WriteString(" ")
		}
	}
}

// decodeToPCM16k converts any container the clients send (Ogg Opus from
// desktop, AAC from Android, WAV from web) to mono float samples at the
// rate TinyASR consumes. ffmpeg is optional at runtime: when it is absent
// the error names the fix instead of a bare exec failure.
func decodeToPCM16k(ctx context.Context, audio []byte) ([]float32, error) {
	ffmpeg, err := exec.LookPath("ffmpeg")
	if err != nil {
		return nil, errors.New("ffmpeg is required to decode dictation audio for TinyASR; install ffmpeg on this server")
	}
	dctx, cancel := context.WithTimeout(ctx, 2*time.Minute)
	defer cancel()
	cmd := exec.CommandContext(dctx, ffmpeg,
		"-v", "error", "-i", "pipe:0", "-vn", "-ac", "1", "-ar", "16000",
		"-f", "f32le", "pipe:1")
	cmd.Stdin = bytes.NewReader(audio)
	var out bytes.Buffer
	cmd.Stdout = &out
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		return nil, fmt.Errorf("ffmpeg decode failed: %w (%s)", err, firstLine(stderr.String()))
	}
	raw := out.Bytes()
	pcm := make([]float32, len(raw)/4)
	for i := range pcm {
		bits := binary.LittleEndian.Uint32(raw[i*4:])
		pcm[i] = math.Float32frombits(bits)
	}
	return pcm, nil
}

func firstLine(s string) string {
	s = strings.TrimSpace(s)
	if i := strings.IndexByte(s, '\n'); i >= 0 {
		s = s[:i]
	}
	return s
}
