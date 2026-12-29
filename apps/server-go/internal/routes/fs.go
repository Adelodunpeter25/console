// File browser & operations routes (/api/fs/*).
//
// Seventh domain on the shared protobuf schema. All JSON payloads are built
// from console.v1 generated types; the {success, data} envelope, SSE framing,
// ETag/304 behavior, and raw-bytes endpoints are unchanged. Trimmed shapes
// (see proto/console/v1/fssvc.proto): entry git status, Rust-only modified_at
// and is_binary, and window duration never crossed populated and are gone;
// grep counts narrow to uint32 so they stay JSON numbers.
package routes

import (
	"errors"
	"fmt"
	fssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/artifacts"
	"github.com/MoeForge/moego/json"
	"io"
	"mime"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gofiber/fiber/v3"
	"google.golang.org/protobuf/proto"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/fff"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func fsTreeEntryToProto(e types.FsTreeEntry) *consolev1.FsTreeEntry {
	out := &consolev1.FsTreeEntry{Name: e.Name, Path: e.Path, IsDir: e.IsDir, IsHidden: e.Hidden}
	if !e.IsDir {
		kind := string(fssvc.PreviewKindForPath(e.Path))
		out.PreviewKind = &kind
		icon := fssvc.FileIconKey(e.Path)
		out.IconKey = &icon
	}
	if e.Size != nil {
		out.Size = func() *uint64 { v := uint64(*e.Size); return &v }()
	}
	for _, c := range e.Children {
		out.Children = append(out.Children, fsTreeEntryToProto(c))
	}
	return out
}

func fsEntriesToProto(list []types.FsTreeEntry) []*consolev1.FsTreeEntry {
	out := make([]*consolev1.FsTreeEntry, 0, len(list))
	for _, e := range list {
		out = append(out, fsTreeEntryToProto(e))
	}
	return out
}

func grepResultToProto(r types.GrepResult) *consolev1.GrepResult {
	out := &consolev1.GrepResult{
		TotalMatched: uint32(r.TotalMatched), FilteredFiles: uint32(r.FilteredFiles),
		NextCursor: r.NextCursor, HasMore: r.HasMore,
	}
	if r.RegexError != "" {
		out.RegexError = &r.RegexError
	}
	for _, m := range r.Matches {
		icon := fssvc.FileIconKey(m.RelPath)
		match := &consolev1.GrepMatch{
			RelPath: m.RelPath, LineNumber: uint32(m.LineNumber), LineContent: m.LineContent, IconKey: &icon,
		}
		for _, rng := range m.MatchRanges {
			match.MatchRanges = append(match.MatchRanges, &consolev1.GrepMatchRange{
				Start: uint32(rng.Start), End: uint32(rng.End),
			})
		}
		out.Matches = append(out.Matches, match)
	}
	return out
}

// entriesResponseCache holds encoded /api/fs/entries bodies tagged with the
// watcher version they were built at. The TTL is a backstop for missed events.
type entriesResponseCache struct {
	mu    sync.Mutex
	items map[string]entriesCacheItem
}

type entriesCacheItem struct {
	version uint64
	at      time.Time
	body    []byte
}

const (
	entriesCacheTTL = 30 * time.Second
	entriesCacheMax = 32
)

var entriesCache = &entriesResponseCache{items: make(map[string]entriesCacheItem)}

func (c *entriesResponseCache) get(key string, version uint64) ([]byte, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	item, ok := c.items[key]
	if !ok || item.version != version || time.Since(item.at) > entriesCacheTTL {
		return nil, false
	}
	return item.body, true
}

func (c *entriesResponseCache) put(key string, version uint64, body []byte) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if len(c.items) >= entriesCacheMax {
		c.items = make(map[string]entriesCacheItem)
	}
	c.items[key] = entriesCacheItem{version: version, at: time.Now(), body: body}
}

func RegisterFsRoutes(app *fiber.App, fs *fssvc.FsService, watch *fssvc.FsWatchService) {
	h := app.Group("/api/fs")

	ok := func(c fiber.Ctx, data any) error {
		return c.JSON(fiber.Map{"success": true, "data": data})
	}
	okProto := func(c fiber.Ctx, msg proto.Message) error {
		raw, err := protoMarshal.Marshal(msg)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return ok(c, json.RawMessage(raw))
	}
	fail := func(c fiber.Ctx, status int, err error) error {
		resp := fiber.Map{"success": false, "error": err.Error()}
		var blocked *fssvc.PreviewBlocked
		if asErr(err, &blocked) {
			resp["code"] = blocked.Code
			for k, v := range blocked.Detail {
				resp[k] = v
			}
		}
		return c.Status(status).JSON(resp)
	}

	h.Get("/browse", func(c fiber.Ctx) error {
		result, err := fs.BrowseDirectory(c.Query("path"), c.Query("hidden") == "true")
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		msg := &consolev1.FsBrowseResult{CurrentPath: result.CurrentPath, Entries: fsEntriesToProto(result.Entries)}
		if result.ParentPath != nil {
			msg.ParentPath = result.ParentPath
		}
		return okProto(c, msg)
	})

	h.Get("/search", func(c fiber.Ctx) error {
		root := c.Query("root")
		if root == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Missing required query param: root"))
		}
		limit := clampInt(fiber.Query[int](c, "limit", 20), 1, 100)
		includeDirs := c.Query("includeDirs") != "false" && c.Query("includeDirs") != "0"
		items, err := fs.SearchFiles(root, c.Query("q", ""), limit, includeDirs)
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		out := make([]*consolev1.FileSearchResult, 0, len(items))
		for _, item := range items {
			result := &consolev1.FileSearchResult{
				RelativePath: item.RelativePath, AbsolutePath: item.AbsolutePath,
				IsDir: item.IsDir, Score: item.Score,
			}
			if !item.IsDir {
				icon := fssvc.FileIconKey(item.AbsolutePath)
				result.IconKey = &icon
			}
			out = append(out, result)
		}
		data, err := marshalProtoList(out)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return ok(c, data)
	})

	// GET /api/fs/grep — content search for the global search panel
	// (⌘⇧F): Aa case, ab whole-word, .* regex toggles.
	h.Get("/grep", func(c fiber.Ctx) error {
		root := c.Query("root")
		if root == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Missing required query param: root"))
		}
		query := c.Query("q")
		if query == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Missing required query param: q"))
		}
		mode := fff.GrepModeRegex
		switch c.Query("mode") {
		case "plain":
			mode = fff.GrepModePlain
		case "fuzzy":
			mode = fff.GrepModeFuzzy
		}
		caseMode, err := fff.ParseCaseMode(c.Query("caseMode"))
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		// No limit param means "everything": the service pages through the index.
		maxMatches := 0
		if c.Query("limit") != "" {
			maxMatches = clampInt(fiber.Query[int](c, "limit", 200), 1, 2000)
		}
		result, err := fs.Grep(root, query, fssvc.GrepOptions{
			Mode:         mode,
			Case:         caseMode,
			WholeWord:    c.Query("wholeWord") == "true",
			ContextLines: clampInt(fiber.Query[int](c, "contextLines", 0), 0, 20),
			MaxMatches:   maxMatches,
			Cursor:       uint32(fiber.Query[int](c, "cursor", 0)),
		})
		if err != nil {
			if errors.Is(err, fssvc.ErrFffUnavailable) {
				return fail(c, fiber.StatusServiceUnavailable, err)
			}
			return fail(c, fiber.StatusBadRequest, err)
		}
		return okProto(c, grepResultToProto(result))
	})

	h.Get("/entries", func(c fiber.Ctx) error {
		dirPath := c.Query("path")
		if dirPath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		dirPath = fssvc.ResolvePath(dirPath)
		maxDepth := fiber.Query[int](c, "depth", 6)
		if maxDepth < 1 || maxDepth > 25 {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'depth' must be an integer between 1 and 25."))
		}
		maxEntries := clampInt(fiber.Query[int](c, "maxEntries", 30000), 1, 100000)
		withSizes := c.Query("withSizes") != "false" && c.Query("withSizes") != "0"
		hidden := c.Query("hidden") == "true"

		// Re-listing and re-encoding a deep tree is expensive and clients refetch
		// it on every fs event, so serve the encoded body until the watcher sees
		// a change. Hidden listings include dotfiles the watcher skips, so they
		// are never cached.
		cacheable := !hidden
		key := fmt.Sprintf("%s|%d|%d|%t", dirPath, maxDepth, maxEntries, withSizes)
		var version uint64
		if cacheable {
			watch.Watch(dirPath)
			version = watch.Version(dirPath)
			if body, hit := entriesCache.get(key, version); hit {
				c.Set("Content-Type", "application/json")
				return c.Send(body)
			}
		}

		entries, err := fs.ListAllEntries(dirPath, maxDepth, hidden,
			fssvc.EntriesOptions{WithSizes: withSizes, MaxEntries: maxEntries})
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		// Flat list, no nested children: clients rebuild the tree from paths.
		body := EncodeFsEntriesResponse(entries)
		if cacheable {
			// version was read before listing, so a change during the walk
			// leaves this entry already stale and it is rebuilt next time.
			entriesCache.put(key, version, body)
		}
		c.Set("Content-Type", "application/json")
		return c.Send(body)
	})

	h.Get("/tree", func(c fiber.Ctx) error {
		dirPath := c.Query("path")
		if dirPath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		dirPath = fssvc.ResolvePath(dirPath)
		maxDepth := fiber.Query[int](c, "depth", 3)
		if maxDepth < 1 || maxDepth > 10 {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'depth' must be an integer between 1 and 10."))
		}
		tree, err := fs.GetDirectoryTree(dirPath, maxDepth, c.Query("hidden") == "true")
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		return okProto(c, &consolev1.FsDirectoryTree{Path: dirPath, TreeFormatted: tree})
	})

	// GET /api/fs/exists — cheap stat for transcript file links. A missing
	// path is a normal answer; a stat error is not.
	h.Get("/exists", func(c fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		exists, isDir, err := fs.PathExists(filePath)
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		return okProto(c, &consolev1.FsExistsResult{
			Path:   fssvc.ResolvePath(filePath),
			Exists: &exists,
			IsDir:  &isDir,
		})
	})

	// GET /api/fs/file/raw — raw bytes for image/SVG preview with ETag/304.
	h.Get("/file/raw", func(c fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		filePath = fssvc.ResolvePath(filePath)
		meta, err := fs.GetImageMeta(filePath)
		if err != nil {
			return fail(c, previewStatus(err), err)
		}
		etag := fssvc.BuildFileETag(meta.SizeBytes, meta.MtimeMs)
		if c.Get("If-None-Match") == etag {
			return c.Status(fiber.StatusNotModified).Send(nil)
		}
		data, err := os.ReadFile(filePath)
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		c.Set("Content-Type", meta.MimeType)
		c.Set("Content-Length", strconv.Itoa(len(data)))
		c.Set("Cache-Control", "private, max-age=30")
		c.Set("ETag", etag)
		return c.Send(data)
	})

	// GET /api/fs/file/download — raw bytes of any single file, streamed with an
	// attachment disposition so a browser or webview saves it to disk instead of
	// trying to render it. Unlike /file/raw this has no type or size gate.
	h.Get("/file/download", func(c fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		filePath = fssvc.ResolvePath(filePath)
		info, err := os.Stat(filePath)
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		if info.IsDir() {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("%q is a directory.", filepath.Base(filePath)))
		}
		name := filepath.Base(filePath)
		contentType := mime.TypeByExtension(strings.ToLower(filepath.Ext(name)))
		if contentType == "" {
			contentType = "application/octet-stream"
		}
		c.Set("Content-Type", contentType)
		c.Set("Content-Disposition", "attachment; filename*=UTF-8''"+url.PathEscape(name))
		c.Set("X-Content-Type-Options", "nosniff")
		return c.SendFile(filePath)
	})

	// GET /api/fs/file/media — video/audio/PDF bytes with Range support so
	// players can scrub. Images stay on /file/raw.
	h.Get("/file/media", func(c fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		filePath = fssvc.ResolvePath(filePath)
		meta, err := fs.StatMedia(filePath)
		if err != nil {
			return fail(c, previewStatus(err), err)
		}
		etag := fssvc.BuildFileETag(meta.SizeBytes, meta.MtimeMs)
		if c.Get("If-None-Match") == etag {
			return c.Status(fiber.StatusNotModified).Send(nil)
		}

		c.Set("Content-Type", meta.MimeType)
		c.Set("Accept-Ranges", "bytes")
		c.Set("Cache-Control", "private, max-age=30")
		c.Set("ETag", etag)
		return serveMediaRange(c, filePath, meta.SizeBytes)
	})

	// GET /api/fs/file/pdf-page — one PDF page rendered to JPEG. Chat media
	// cards use this instead of relying on the webview's native PDF plugin.
	h.Get("/file/pdf-page", func(c fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		filePath = fssvc.ResolvePath(filePath)
		if strings.ToLower(filepath.Ext(filePath)) != ".pdf" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Only PDF files can be rendered as pages."))
		}
		page, err := strconv.Atoi(c.Query("page", "1"))
		if err != nil || page < 1 {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("A valid 'page' is required."))
		}
		dpi, err := strconv.Atoi(c.Query("dpi", "100"))
		if err != nil || dpi <= 0 {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("A valid 'dpi' is required."))
		}
		etag, err := fssvc.PdfPageETag(filePath, page, dpi)
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		c.Set("Cache-Control", "private, max-age=3600")
		c.Set("ETag", etag)
		if c.Get("If-None-Match") == etag {
			return c.SendStatus(fiber.StatusNotModified)
		}
		data, err := fssvc.RenderPdfPage(filePath, page, dpi)
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		c.Set("Content-Type", "image/jpeg")
		c.Set("Content-Length", strconv.Itoa(len(data)))
		return c.Send(data)
	})

	// GET /api/fs/file/html — sandboxed HTML page with serve-time theme/bridge
	// bootstrap. CSP sandbox gives the page an opaque origin (no cookies,
	// storage, or API access) while allowing scripts and forms.
	h.Get("/file/html", func(c fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		filePath = fssvc.ResolvePath(filePath)
		if !artifacts.IsHTMLPath(filePath) {
			return fail(c, fiber.StatusForbidden, fmt.Errorf("%q is not an HTML file.", filePath))
		}
		info, err := os.Stat(filePath)
		if err != nil {
			return fail(c, previewStatus(err), err)
		}
		if info.IsDir() {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("%q is a directory.", filePath))
		}
		if info.Size() > artifacts.MaxFileBytes {
			return fail(c, fiber.StatusRequestEntityTooLarge, fmt.Errorf("HTML file exceeds %d bytes.", artifacts.MaxFileBytes))
		}
		etagBase := fssvc.BuildFileETag(info.Size(), info.ModTime().UnixMilli()) + "-" + c.Query("theme", "dark")
		data, err := os.ReadFile(filePath)
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		raw := string(data)
		if !artifacts.LooksLikeDocument(raw) {
			return fail(c, fiber.StatusForbidden, fmt.Errorf("%q does not look like an HTML document.", filePath))
		}
		theme := artifacts.ThemeFor(c.Query("theme", "dark"))
		// Card mode: the chat embeds the page as a scaled fixed viewport, so
		// the frame, not the document, bounds the height. The ETag includes it
		// because the served markup differs.
		cardViewport := c.Query("viewport") == "card"
		etag := etagBase + "-card-" + strconv.FormatBool(cardViewport)
		if c.Get("If-None-Match") == etag {
			return c.Status(fiber.StatusNotModified).Send(nil)
		}
		body := artifacts.InjectBootstrap(raw, artifacts.BootstrapMarkup(theme, cardViewport))
		c.Set("Content-Type", "text/html; charset=utf-8")
		c.Set("Content-Security-Policy", "sandbox allow-scripts allow-forms allow-popups allow-downloads")
		c.Set("X-Content-Type-Options", "nosniff")
		c.Set("Cache-Control", "private, max-age=30")
		c.Set("ETag", etag)
		return c.SendString(body)
	})

	h.Get("/file", func(c fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		filePath = fssvc.ResolvePath(filePath)
		result, err := fs.ReadFileContentWithMeta(filePath, fiber.Query[int](c, "startLine", 0), fiber.Query[int](c, "endLine", 0))
		if err != nil {
			return fail(c, previewStatus(err), err)
		}
		etag := fssvc.BuildFileETag(result.SizeBytes, result.MtimeMs)
		if c.Get("If-None-Match") == etag {
			return c.Status(fiber.StatusNotModified).Send(nil)
		}
		c.Set("ETag", etag)
		c.Set("Cache-Control", "private, max-age=5")
		return okProto(c, &consolev1.FsFileContent{Path: filePath, Content: result.Content})
	})

	// Separate from POST /api/fs/file above, which stays a plain truncating
	// write for the mobile clients. This one is atomic, keeps the target's
	// permissions, and refuses a stale buffer via the ETag conflict check.
	h.Post("/save", func(c fiber.Ctx) error {
		var body consolev1.SaveFileRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &body); err != nil || body.Path == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Field 'path' is required."))
		}
		result, err := fs.SaveFileContent(body.Path, body.Content, body.GetBaseEtag())
		if err != nil {
			var changed *fssvc.FileChangedError
			if asErrAlias(err, &changed) {
				resp := fiber.Map{
					"success": false,
					"error":   err.Error(),
					"code":    "FILE_CHANGED",
					"etag":    changed.CurrentEtag,
				}
				return c.Status(fiber.StatusConflict).JSON(resp)
			}
			return fail(c, fiber.StatusBadRequest, err)
		}
		return okProto(c, &consolev1.SaveFileResponse{
			Path:      result.Path,
			Etag:      result.Etag,
			SizeBytes: uint64(result.SizeBytes),
			MtimeMs:   result.MtimeMs,
		})
	})

	h.Delete("/file", func(c fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		if _, err := fs.DeleteFile(filePath); err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		return okProto(c, &consolev1.FileDeleteResponse{Path: filePath, Deleted: true})
	})

	h.Post("/dir", func(c fiber.Ctx) error {
		var body consolev1.CreateDirRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &body); err != nil || body.Path == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Field 'path' is required."))
		}
		if _, err := fs.CreateDirectory(body.Path); err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		return okProto(c, &consolev1.DirCreateResponse{Path: body.Path, Created: true})
	})

	h.Delete("/dir", func(c fiber.Ctx) error {
		dirPath := c.Query("path")
		if dirPath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		if _, err := fs.DeleteDirectory(dirPath); err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		return okProto(c, &consolev1.DirDeleteResponse{Path: dirPath, Deleted: true})
	})

	// GET /api/fs/watch — SSE stream of debounced fsChange events.
	h.Get("/watch", func(c fiber.Ctx) error {
		projectPath := c.Query("path")
		if projectPath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		watch.Watch(projectPath)
		return streamSSE(c, func(sse *sseStream) {
			events := watch.Subscribe(projectPath)
			defer watch.Unsubscribe(events)
			// Event pump + heartbeat in the stream goroutine; Send's error
			// signals a disconnected client.
			ticker := time.NewTicker(15 * time.Second)
			defer ticker.Stop()
			for {
				select {
				case <-sse.Done():
					return
				case evt := <-events:
					msg := &consolev1.FsChangeEvent{Type: evt.Type, ProjectPath: evt.ProjectPath}
					if evt.EventPath != "" {
						msg.EventPath = &evt.EventPath
					}
					raw, err := protoMarshal.Marshal(msg)
					if err != nil {
						return
					}
					if err := sse.Send("fsChange", string(raw)); err != nil {
						return
					}
				case <-ticker.C:
					if err := sse.Send("ping", ""); err != nil {
						return
					}
				}
			}
		})
	})
}

func clampInt(v, min, max int) int {
	if v < min {
		return min
	}
	if v > max {
		return max
	}
	return v
}

func asErr(err error, target **fssvc.PreviewBlocked) bool {
	var b *fssvc.PreviewBlocked
	if ok := errorsAs(err, &b); ok {
		*target = b
		return true
	}
	return false
}

func asErrAlias[T any](err error, target **T) bool {
	var typed *T
	if ok := errorsAs(err, &typed); ok {
		*target = typed
		return true
	}
	return false
}

func previewStatus(err error) int {
	var blocked *fssvc.PreviewBlocked
	if ok := errorsAs(err, &blocked); ok {
		return blocked.Status
	}
	return fiber.StatusBadRequest
}

// serveMediaRange streams the file and answers a single-range Range request
// with 206. WKWebView's media stack refuses to play a video whose server
// ignores Range, and fiber's SendFile does not honor it.
func serveMediaRange(c fiber.Ctx, filePath string, size int64) error {
	f, err := os.Open(filePath)
	if err != nil {
		return fiber.NewError(previewStatus(err), err.Error())
	}
	start, end, partial, ok := parseByteRange(c.Get("Range"), size)
	if !ok {
		f.Close()
		c.Set("Content-Range", fmt.Sprintf("bytes */%d", size))
		return c.SendStatus(fiber.StatusRequestedRangeNotSatisfiable)
	}
	length := end - start + 1
	if partial {
		c.Status(fiber.StatusPartialContent)
		c.Set("Content-Range", fmt.Sprintf("bytes %d-%d/%d", start, end, size))
	}
	return c.SendStream(readCloser{io.NewSectionReader(f, start, length), f}, int(length))
}

type readCloser struct {
	io.Reader
	io.Closer
}

// parseByteRange handles "bytes=a-b", "bytes=a-" and "bytes=-n". Multi-range
// and malformed headers fall back to the whole file, as the spec allows.
func parseByteRange(header string, size int64) (start, end int64, partial, ok bool) {
	whole := func() (int64, int64, bool, bool) { return 0, size - 1, false, true }
	spec, found := strings.CutPrefix(header, "bytes=")
	if !found || strings.Contains(spec, ",") {
		return whole()
	}
	a, b, found := strings.Cut(spec, "-")
	if !found {
		return whole()
	}
	if a == "" {
		n, err := strconv.ParseInt(b, 10, 64)
		if err != nil || n <= 0 {
			return whole()
		}
		return max(size-n, 0), size - 1, true, size > 0
	}
	start, err := strconv.ParseInt(a, 10, 64)
	if err != nil || start < 0 {
		return whole()
	}
	end = size - 1
	if b != "" {
		e, err := strconv.ParseInt(b, 10, 64)
		if err != nil || e < start {
			return whole()
		}
		end = min(e, size-1)
	}
	return start, end, true, start < size
}
