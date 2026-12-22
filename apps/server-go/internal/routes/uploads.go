// Composer generic file uploads: the client sends one file here; the server
// stores it under ~/.console/uploads/<sessionID>/<uploadID>/<name> and
// returns the absolute path, which the composer inserts as a file-mention
// chip. The agent then reads the file with read_file/grep/bash as needed —
// the bytes never enter the prompt, so this works for any file type and any
// model, including ones without document support.
//
// The file must live on the server, not the client machine: the desktop can
// point at a remote daemon, and only a server-side path is visible to the
// model's tools. Same rule as pastes.go.
package routes

import (
	"crypto/rand"
	"encoding/base64"
	"encoding/hex"
	"fmt"
	"io"
	"log/slog"
	"mime/multipart"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// uploadMaxBytes bounds one uploaded file. 50 MiB matches the in-app cap the
// clients enforce before sending; the server still streams with a hard limit
// because clients cannot be trusted to police themselves. The global read
// timeout is disabled (see routes.go) so a slow uplink cannot abort a
// near-limit upload mid-body.
const uploadMaxBytes = int64(50 << 20)

const uploadFileStaleAfter = 7 * 24 * time.Hour

// chunkedUpload tracks one in-flight chunked upload. The client sends raw
// byte chunks with X-Upload-Id / X-Upload-Name / X-Upload-Total headers so it
// can render a percent while a large file climbs the wire; the file finalizes
// into the ordinary uploads dir when the received bytes reach the total.
type chunkedUpload struct {
	sessionID string
	path      string
	dir       string
	name      string
	written   int64
	total     int64
	lastSeen  time.Time
}

var (
	chunkedMu      sync.Mutex
	chunkedUploads = map[string]*chunkedUpload{}
)

type uploadResult struct {
	Name string `json:"name"`
	Path string `json:"path"`
	Size int64  `json:"size"`
}

// unsentUploadID stands in for a session id for files attached before their chat
// exists. No session record backs it, so its contents are only swept by age.
const unsentUploadID = "unsent"

func acceptsUploads(runs *run.Service, id string) bool {
	return id == unsentUploadID || runs.SessionExists(id)
}

var errUploadTooLarge = fmt.Errorf("upload exceeds size limit")

// RegisterUploadRoutes wires POST /api/sessions/:id/uploads (multipart field
// "file") and its hourly sweeper: dead-session dirs go at once, live-session
// uploads after 7 days unused.
func RegisterUploadRoutes(app *fiber.App, runs *run.Service) {
	app.Post("/api/sessions/:id/uploads", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		if !acceptsUploads(runs, sessionID) {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "No session '" + sessionID + "'."})
		}
		file, err := c.FormFile("file")
		if err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "A file is required in the 'file' field."})
		}
		if file.Size > uploadMaxBytes {
			return c.Status(fiber.StatusRequestEntityTooLarge).JSON(fiber.Map{"success": false, "error": "File is too large (50 MB limit)."})
		}
		result, err := writeUpload(sessionID, file)
		if err != nil {
			if err == errUploadTooLarge {
				return c.Status(fiber.StatusRequestEntityTooLarge).JSON(fiber.Map{"success": false, "error": "File is too large (50 MB limit)."})
			}
			slog.Warn("file upload failed", "session", sessionID, "error", err)
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "Failed to store uploaded file."})
		}
		return c.JSON(fiber.Map{"success": true, "data": result})
	})

	// DELETE /api/sessions/:id/uploads — drop one upload (a removed composer
	// chip) so its bytes do not wait for the sweeper. The body names the path
	// the upload returned; its per-upload directory goes with it.
	app.Delete("/api/sessions/:id/uploads", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		var body struct {
			Path string `json:"path"`
		}
		if err := c.Bind().Body(&body); err != nil || body.Path == "" {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "Field 'path' is required."})
		}
		clean, err := uploadedFile(sessionID, body.Path)
		if err != nil {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		dir := filepath.Dir(clean)
		if filepath.Dir(dir) != filepath.Clean(utils.UploadsSessionDir(sessionID)) {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "attachment path is not an upload of this session"})
		}
		_, statErr := os.Stat(dir)
		if rmErr := os.RemoveAll(dir); rmErr != nil {
			slog.Warn("upload delete failed", "session", sessionID, "error", rmErr)
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "Failed to delete upload."})
		}
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"deleted": statErr == nil}})
	})

	// Chunked upload: the client POSTs raw byte chunks so it can show a
	// percent while the file climbs the wire. Headers carry the identity:
	// X-Upload-Id (absent on the first chunk — the response hands one back),
	// X-Upload-Name, and X-Upload-Total. The final chunk returns the same
	// payload as the plain multipart endpoint.
	app.Post("/api/sessions/:id/uploads/chunks", func(c fiber.Ctx) error {
		sessionID := c.Params("id")
		if !acceptsUploads(runs, sessionID) {
			return c.Status(fiber.StatusNotFound).JSON(fiber.Map{"success": false, "error": "No session '" + sessionID + "'."})
		}
		name := sanitizeUploadName(c.Get("X-Upload-Name"))
		totalStr := c.Get("X-Upload-Total")
		total, err := strconv.ParseInt(totalStr, 10, 64)
		if err != nil || total <= 0 || total > uploadMaxBytes {
			return c.Status(fiber.StatusBadRequest).JSON(fiber.Map{"success": false, "error": "A valid X-Upload-Total header is required (50 MB limit)."})
		}
		body := c.Body()

		chunkedMu.Lock()
		requestID := c.Get("X-Upload-Id")
		upload, ok := chunkedUploads[requestID]
		if ok && (upload.sessionID != sessionID || upload.total != total || upload.name != name) {
			ok = false
		}
		uploadID := requestID
		if !ok {
			idBytes := make([]byte, 8)
			if _, randErr := rand.Read(idBytes); randErr != nil {
				chunkedMu.Unlock()
				return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "Failed to start upload."})
			}
			uploadID = "upload_" + hex.EncodeToString(idBytes)
			dir := filepath.Join(utils.UploadsSessionDir(sessionID), uploadID)
			if mkdirErr := os.MkdirAll(dir, 0o700); mkdirErr != nil {
				chunkedMu.Unlock()
				slog.Warn("chunked upload failed", "session", sessionID, "error", mkdirErr)
				return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "Failed to store uploaded file."})
			}
			upload = &chunkedUpload{
				sessionID: sessionID,
				path:      filepath.Join(dir, name),
				dir:       dir,
				name:      name,
				total:     total,
			}
			chunkedUploads[uploadID] = upload
			c.Set("X-Upload-Id", uploadID)
		}
		upload.written += int64(len(body))
		upload.lastSeen = time.Now()
		path, done := upload.path, upload.written >= upload.total
		chunkedMu.Unlock()

		if int64(len(body)) > uploadMaxBytes || upload.written > uploadMaxBytes {
			abortChunkedUpload(uploadID)
			return c.Status(fiber.StatusRequestEntityTooLarge).JSON(fiber.Map{"success": false, "error": "File is too large (50 MB limit)."})
		}
		if len(body) > 0 {
			if appendErr := appendChunk(upload.path, body); appendErr != nil {
				abortChunkedUpload(uploadID)
				slog.Warn("chunked upload failed", "session", sessionID, "error", appendErr)
				return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "Failed to store uploaded file."})
			}
		}
		if !done {
			return c.JSON(fiber.Map{"success": true, "data": fiber.Map{"uploadId": uploadID, "received": upload.written}})
		}

		chunkedMu.Lock()
		delete(chunkedUploads, uploadID)
		chunkedMu.Unlock()
		size := upload.written
		return c.JSON(fiber.Map{"success": true, "data": fiber.Map{
			"uploadId": uploadID,
			"received": size,
			"name":     upload.name,
			"path":     path,
			"size":     size,
		}})
	})

	// Abandoned chunked uploads: drop registry entries idle for a while and
	// their partial files. Finished uploads live in the ordinary uploads dir
	// under the same sweeper as everything else.
	go func() {
		defer crashreport.Recover()
		for range time.Tick(10 * time.Minute) {
			chunkedMu.Lock()
			var stale []string
			for id, upload := range chunkedUploads {
				if time.Since(upload.lastSeen) > 30*time.Minute {
					stale = append(stale, id)
				}
			}
			dirs := make([]string, 0, len(stale))
			for _, id := range stale {
				dirs = append(dirs, chunkedUploads[id].dir)
				delete(chunkedUploads, id)
			}
			chunkedMu.Unlock()
			for _, dir := range dirs {
				_ = os.RemoveAll(dir)
			}
		}
	}()

	go func() {
		defer crashreport.Recover()
		sweepUploads(utils.UploadsDir(), runs.SessionRecordExists)
	}()
}

// uploadedFile resolves path to a file this session uploaded. Anything outside
// the session's uploads dir is refused so a request cannot name arbitrary files.
func uploadedFile(sessionID, path string) (string, error) {
	root := filepath.Clean(utils.UploadsSessionDir(sessionID))
	clean := filepath.Clean(path)
	rel, err := filepath.Rel(root, clean)
	if err != nil || rel == "." || rel == ".." || strings.HasPrefix(rel, ".."+string(filepath.Separator)) || filepath.IsAbs(rel) {
		return "", fmt.Errorf("attachment path is not an upload of this session")
	}
	return clean, nil
}

// readUploadedImage returns the base64 bytes of an uploaded image attachment.
func readUploadedImage(sessionID, path string) (string, error) {
	clean, err := uploadedFile(sessionID, path)
	if err != nil {
		return "", err
	}
	info, err := os.Stat(clean)
	if err != nil || !info.Mode().IsRegular() {
		return "", fmt.Errorf("uploaded attachment %q is no longer available", filepath.Base(clean))
	}
	if info.Size() > uploadMaxBytes {
		return "", errUploadTooLarge
	}
	raw, err := os.ReadFile(clean)
	if err != nil {
		return "", fmt.Errorf("read uploaded attachment: %w", err)
	}
	return base64.StdEncoding.EncodeToString(raw), nil
}

func appendChunk(path string, chunk []byte) error {
	dst, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0o600)
	if err != nil {
		return fmt.Errorf("open upload: %w", err)
	}
	if _, err := dst.Write(chunk); err != nil {
		dst.Close()
		return fmt.Errorf("write upload: %w", err)
	}
	return dst.Close()
}

// abortChunkedUpload drops a failed upload's registry entry and partial file.
func abortChunkedUpload(uploadID string) {
	if uploadID == "" {
		return
	}
	chunkedMu.Lock()
	upload, ok := chunkedUploads[uploadID]
	delete(chunkedUploads, uploadID)
	chunkedMu.Unlock()
	if ok {
		_ = os.RemoveAll(upload.dir)
	}
}

func writeUpload(sessionID string, file *multipart.FileHeader) (uploadResult, error) {
	src, err := file.Open()
	if err != nil {
		return uploadResult{}, fmt.Errorf("open upload: %w", err)
	}
	defer src.Close()

	name := sanitizeUploadName(file.Filename)
	idBytes := make([]byte, 8)
	if _, err := rand.Read(idBytes); err != nil {
		return uploadResult{}, err
	}
	uploadID := "upload_" + hex.EncodeToString(idBytes)
	uploadDir := filepath.Join(utils.UploadsSessionDir(sessionID), uploadID)
	if err := os.MkdirAll(uploadDir, 0o700); err != nil {
		return uploadResult{}, fmt.Errorf("create upload dir: %w", err)
	}
	path := filepath.Join(uploadDir, name)

	dst, err := os.OpenFile(path, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o600)
	if err != nil {
		_ = os.RemoveAll(uploadDir)
		return uploadResult{}, fmt.Errorf("create upload file: %w", err)
	}
	written, copyErr := io.Copy(dst, io.LimitReader(src, uploadMaxBytes+1))
	closeErr := dst.Close()
	if copyErr != nil {
		_ = os.RemoveAll(uploadDir)
		return uploadResult{}, fmt.Errorf("write upload: %w", copyErr)
	}
	if closeErr != nil {
		_ = os.RemoveAll(uploadDir)
		return uploadResult{}, fmt.Errorf("close upload: %w", closeErr)
	}
	if written > uploadMaxBytes {
		_ = os.RemoveAll(uploadDir)
		return uploadResult{}, errUploadTooLarge
	}
	return uploadResult{Name: name, Path: path, Size: written}, nil
}

// sanitizeUploadName keeps a single safe path segment: basename only, control
// characters, path separators and spaces replaced (a space would split the
// `@path` mention the composer inserts, since mentions end at whitespace),
// trailing dots/spaces trimmed (Windows), capped at 255 bytes without
// splitting a rune or losing the extension.
func sanitizeUploadName(value string) string {
	name := filepath.Base(strings.ReplaceAll(value, "\\", "/"))
	var b strings.Builder
	for _, r := range name {
		if r < 0x20 || r == 0x7f || r == ' ' || strings.ContainsRune("/\\:*?\"<>|", r) {
			b.WriteRune('_')
		} else {
			b.WriteRune(r)
		}
	}
	name = strings.TrimRight(strings.Trim(b.String(), " "), ".")
	if name == "" || name == "." || name == ".." {
		return "upload"
	}
	const maxNameBytes = 255
	if len(name) <= maxNameBytes {
		return name
	}
	ext := filepath.Ext(name)
	if len(ext) >= maxNameBytes {
		ext = ""
	}
	cut := maxNameBytes - len(ext)
	stem := name[:cut]
	for len(stem) > 0 && !utf8.ValidString(stem) {
		stem = stem[:len(stem)-1]
	}
	return stem + ext
}

func sweepUploads(dir string, sessionExists func(string) bool) {
	ticker := time.NewTicker(time.Hour)
	defer ticker.Stop()
	for range ticker.C {
		sweepUploadsOnce(dir, sessionExists)
	}
}

// SweepUploadsOnce exposes one sweeper pass for tests.
func SweepUploadsOnce(dir string, sessionExists func(string) bool) {
	sweepUploadsOnce(dir, sessionExists)
}

func sweepUploadsOnce(dir string, sessionExists func(string) bool) {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return
	}
	now := time.Now()
	for _, entry := range entries {
		if !entry.IsDir() {
			continue
		}
		sessionID := entry.Name()
		path := filepath.Join(dir, sessionID)
		// A session that no longer exists has nothing left that can reference
		// its uploads — drop the whole directory regardless of age.
		if sessionID != unsentUploadID && sessionExists != nil && !sessionExists(sessionID) {
			_ = os.RemoveAll(path)
			continue
		}
		uploads, err := os.ReadDir(path)
		if err != nil {
			continue
		}
		staleOnly := len(uploads) > 0
		for _, up := range uploads {
			if !up.IsDir() {
				staleOnly = false
				continue
			}
			info, statErr := up.Info()
			if statErr != nil {
				staleOnly = false
				continue
			}
			if now.Sub(info.ModTime()) > uploadFileStaleAfter {
				_ = os.RemoveAll(filepath.Join(path, up.Name()))
				continue
			}
			staleOnly = false
		}
		if staleOnly || len(uploads) == 0 {
			_ = os.Remove(path)
		}
	}
}
