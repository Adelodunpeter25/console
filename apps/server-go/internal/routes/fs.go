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
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/htmlrender"
	"github.com/MoeForge/moego/json"
	"os"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gofiber/fiber/v2"
	"google.golang.org/protobuf/proto"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/fff"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func fsTreeEntryToProto(e types.FsTreeEntry) *consolev1.FsTreeEntry {
	out := &consolev1.FsTreeEntry{Name: e.Name, Path: e.Path, IsDir: e.IsDir}
	if !e.IsDir {
		kind := string(fssvc.PreviewKindForPath(e.Path))
		out.PreviewKind = &kind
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
		match := &consolev1.GrepMatch{
			RelPath: m.RelPath, LineNumber: uint32(m.LineNumber), LineContent: m.LineContent,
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

	ok := func(c *fiber.Ctx, data any) error {
		return c.JSON(fiber.Map{"success": true, "data": data})
	}
	okProto := func(c *fiber.Ctx, msg proto.Message) error {
		raw, err := protoMarshal.Marshal(msg)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return ok(c, json.RawMessage(raw))
	}
	fail := func(c *fiber.Ctx, status int, err error) error {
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

	// GET /api/fs/browse
	h.Get("/browse", func(c *fiber.Ctx) error {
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

	// GET /api/fs/search
	h.Get("/search", func(c *fiber.Ctx) error {
		root := c.Query("root")
		if root == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Missing required query param: root"))
		}
		limit := clampInt(c.QueryInt("limit", 20), 1, 100)
		includeDirs := c.Query("includeDirs") != "false" && c.Query("includeDirs") != "0"
		items, err := fs.SearchFiles(root, c.Query("q", ""), limit, includeDirs)
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		out := make([]*consolev1.FileSearchResult, 0, len(items))
		for _, item := range items {
			out = append(out, &consolev1.FileSearchResult{
				RelativePath: item.RelativePath, AbsolutePath: item.AbsolutePath,
				IsDir: item.IsDir, Score: item.Score,
			})
		}
		data, err := marshalProtoList(out)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return ok(c, data)
	})

	// GET /api/fs/grep — content search for the global search panel
	// (⌘⇧F): Aa case, ab whole-word, .* regex toggles.
	h.Get("/grep", func(c *fiber.Ctx) error {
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
			maxMatches = clampInt(c.QueryInt("limit", 200), 1, 2000)
		}
		result, err := fs.Grep(root, query, fssvc.GrepOptions{
			Mode:         mode,
			Case:         caseMode,
			WholeWord:    c.Query("wholeWord") == "true",
			ContextLines: clampInt(c.QueryInt("contextLines", 0), 0, 20),
			MaxMatches:   maxMatches,
			Cursor:       uint32(c.QueryInt("cursor", 0)),
		})
		if err != nil {
			if errors.Is(err, fssvc.ErrFffUnavailable) {
				return fail(c, fiber.StatusServiceUnavailable, err)
			}
			return fail(c, fiber.StatusBadRequest, err)
		}
		return okProto(c, grepResultToProto(result))
	})

	// GET /api/fs/entries
	h.Get("/entries", func(c *fiber.Ctx) error {
		dirPath := c.Query("path")
		if dirPath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		dirPath = fssvc.ResolvePath(dirPath)
		maxDepth := c.QueryInt("depth", 6)
		if maxDepth < 1 || maxDepth > 25 {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'depth' must be an integer between 1 and 25."))
		}
		maxEntries := clampInt(c.QueryInt("maxEntries", 30000), 1, 100000)
		withSizes := c.Query("withSizes") != "false" && c.Query("withSizes") != "0"
		hidden := c.Query("hidden") == "true"

		// Re-listing and re-encoding a deep tree is expensive and clients refetch
		// it on every fs event, so serve the encoded body until the watcher sees
		// a change. Hidden listings include ignored dirs the watcher skips, so
		// they are never cached.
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

	// GET /api/fs/tree
	h.Get("/tree", func(c *fiber.Ctx) error {
		dirPath := c.Query("path")
		if dirPath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		dirPath = fssvc.ResolvePath(dirPath)
		maxDepth := c.QueryInt("depth", 3)
		if maxDepth < 1 || maxDepth > 10 {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'depth' must be an integer between 1 and 10."))
		}
		tree, err := fs.GetDirectoryTree(dirPath, maxDepth, c.Query("hidden") == "true")
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		return okProto(c, &consolev1.FsDirectoryTree{Path: dirPath, TreeFormatted: tree})
	})

	// GET /api/fs/file/raw — raw bytes for image/SVG preview with ETag/304.
	h.Get("/file/raw", func(c *fiber.Ctx) error {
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

	// GET /api/fs/file/media — video/audio/PDF bytes with Range support so
	// players can scrub. Images stay on /file/raw.
	h.Get("/file/media", func(c *fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		filePath = fssvc.ResolvePath(filePath)
		meta, err := fs.GetMediaMeta(filePath)
		if err != nil {
			return fail(c, previewStatus(err), err)
		}
		etag := fssvc.BuildFileETag(meta.SizeBytes, meta.MtimeMs)
		if c.Get("If-None-Match") == etag {
			return c.Status(fiber.StatusNotModified).Send(nil)
		}

		// Parse the Range header up front so an unsatisfiable request never
		// opens the file.
		start, end := int64(0), meta.SizeBytes-1
		ranged := false
		if rangeHeader := c.Get("Range"); rangeHeader != "" {
			s, e, ok := parseMediaRange(rangeHeader, meta.SizeBytes)
			if !ok {
				c.Set("Content-Range", fmt.Sprintf("bytes */%d", meta.SizeBytes))
				return c.Status(fiber.StatusRequestedRangeNotSatisfiable).Send(nil)
			}
			start, end, ranged = s, e, true
		}

		data, err := os.ReadFile(filePath)
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		payload := data
		status := fiber.StatusOK
		if ranged {
			// The file could have shrunk between Stat and ReadFile.
			if start >= int64(len(data)) {
				c.Set("Content-Range", fmt.Sprintf("bytes */%d", meta.SizeBytes))
				return c.Status(fiber.StatusRequestedRangeNotSatisfiable).Send(nil)
			}
			if end >= int64(len(data)) {
				end = int64(len(data)) - 1
			}
			payload = data[start : end+1]
			status = fiber.StatusPartialContent
			c.Set("Content-Range", fmt.Sprintf("bytes %d-%d/%d", start, end, meta.SizeBytes))
		}
		c.Set("Content-Type", meta.MimeType)
		c.Set("Content-Length", strconv.Itoa(len(payload)))
		c.Set("Accept-Ranges", "bytes")
		c.Set("Cache-Control", "private, max-age=30")
		c.Set("ETag", etag)
		return c.Status(status).Send(payload)
	})

	// GET /api/fs/file/html — sandboxed HTML page with serve-time theme/bridge
	// bootstrap. CSP sandbox gives the page an opaque origin (no cookies,
	// storage, or API access) while allowing scripts and forms.
	h.Get("/file/html", func(c *fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		filePath = fssvc.ResolvePath(filePath)
		if !htmlrender.IsHTMLPath(filePath) {
			return fail(c, fiber.StatusForbidden, fmt.Errorf("%q is not an HTML file.", filePath))
		}
		info, err := os.Stat(filePath)
		if err != nil {
			return fail(c, previewStatus(err), err)
		}
		if info.IsDir() {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("%q is a directory.", filePath))
		}
		if info.Size() > htmlrender.MaxFileBytes {
			return fail(c, fiber.StatusRequestEntityTooLarge, fmt.Errorf("HTML file exceeds %d bytes.", htmlrender.MaxFileBytes))
		}
		etag := fssvc.BuildFileETag(info.Size(), info.ModTime().UnixMilli()) + "-" + c.Query("theme", "dark")
		if c.Get("If-None-Match") == etag {
			return c.Status(fiber.StatusNotModified).Send(nil)
		}
		data, err := os.ReadFile(filePath)
		if err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		raw := string(data)
		if !htmlrender.LooksLikeDocument(raw) {
			return fail(c, fiber.StatusForbidden, fmt.Errorf("%q does not look like an HTML document.", filePath))
		}
		theme := htmlrender.ThemeFor(c.Query("theme", "dark"))
		body := htmlrender.InjectBootstrap(raw, htmlrender.BootstrapMarkup(theme))
		c.Set("Content-Type", "text/html; charset=utf-8")
		c.Set("Content-Security-Policy", "sandbox allow-scripts allow-forms allow-popups allow-downloads")
		c.Set("X-Content-Type-Options", "nosniff")
		c.Set("Cache-Control", "private, max-age=30")
		c.Set("ETag", etag)
		return c.SendString(body)
	})

	// GET /api/fs/file
	h.Get("/file", func(c *fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		filePath = fssvc.ResolvePath(filePath)
		result, err := fs.ReadFileContentWithMeta(filePath, c.QueryInt("startLine", 0), c.QueryInt("endLine", 0))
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

	// POST /api/fs/save
	// Separate from POST /api/fs/file above, which stays a plain truncating
	// write for the mobile clients. This one is atomic, keeps the target's
	// permissions, and refuses a stale buffer via the ETag conflict check.
	h.Post("/save", func(c *fiber.Ctx) error {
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

	// DELETE /api/fs/file
	h.Delete("/file", func(c *fiber.Ctx) error {
		filePath := c.Query("path")
		if filePath == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Query parameter 'path' is required."))
		}
		if _, err := fs.DeleteFile(filePath); err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		return okProto(c, &consolev1.FileDeleteResponse{Path: filePath, Deleted: true})
	})

	// POST /api/fs/dir
	h.Post("/dir", func(c *fiber.Ctx) error {
		var body consolev1.CreateDirRequest
		if err := protoUnmarshal.Unmarshal(c.Body(), &body); err != nil || body.Path == "" {
			return fail(c, fiber.StatusBadRequest, fmt.Errorf("Field 'path' is required."))
		}
		if _, err := fs.CreateDirectory(body.Path); err != nil {
			return fail(c, fiber.StatusBadRequest, err)
		}
		return okProto(c, &consolev1.DirCreateResponse{Path: body.Path, Created: true})
	})

	// DELETE /api/fs/dir
	h.Delete("/dir", func(c *fiber.Ctx) error {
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
	h.Get("/watch", func(c *fiber.Ctx) error {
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

// parseMediaRange parses a single `bytes=start-end` Range header against
// total size. Returns (start, end, ok); ok=false means the header was
// malformed or unsatisfiable and the caller should answer 416.
func parseMediaRange(header string, total int64) (int64, int64, bool) {
	if !strings.HasPrefix(header, "bytes=") {
		return 0, 0, false
	}
	spec := strings.TrimPrefix(header, "bytes=")
	if strings.Contains(spec, ",") {
		return 0, 0, false // multi-range unsupported
	}
	startStr, endStr, found := strings.Cut(spec, "-")
	if !found {
		return 0, 0, false
	}
	if total <= 0 {
		return 0, 0, false
	}
	var start, end int64
	if startStr == "" {
		// Suffix range: last N bytes.
		n, err := strconv.ParseInt(endStr, 10, 64)
		if err != nil || n <= 0 {
			return 0, 0, false
		}
		start = total - n
		if start < 0 {
			start = 0
		}
		end = total - 1
	} else {
		var err error
		start, err = strconv.ParseInt(startStr, 10, 64)
		if err != nil || start < 0 || start >= total {
			return 0, 0, false
		}
		if endStr == "" {
			end = total - 1
		} else {
			end, err = strconv.ParseInt(endStr, 10, 64)
			if err != nil || end < start {
				return 0, 0, false
			}
			if end >= total {
				end = total - 1
			}
		}
	}
	return start, end, true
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
