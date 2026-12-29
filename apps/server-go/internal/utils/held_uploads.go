package utils

import (
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"time"
)

// UnsentUploadID stands in for a session id for files attached before their
// chat exists.
const UnsentUploadID = "unsent"

// unsentStaleAfter is how long a held file survives if no prompt ever names it.
const unsentStaleAfter = 3 * 24 * time.Hour

// SentMarker joins a held file to a chat that sent it, as an empty file beside
// it, so the file lives as long as that chat does.
const SentMarker = ".sent-"

// MarkHeldFilesSent records that sessionID's prompt names these files. Paths
// outside the holding areas are ignored.
func MarkHeldFilesSent(sessionID string, paths []string) {
	uploads := filepath.Join(UploadsDir(), UnsentUploadID)
	pastes := filepath.Join(PastesDir(), UnsentUploadID)
	for _, path := range paths {
		path = filepath.Clean(path)
		var marker string
		switch {
		case filepath.Dir(filepath.Dir(path)) == uploads:
			marker = filepath.Join(filepath.Dir(path), SentMarker+sessionID)
		case filepath.Dir(path) == pastes:
			// Paste names are short and share one directory, so the marker
			// carries the file's name.
			marker = path + SentMarker + sessionID
		default:
			continue
		}
		if _, err := os.Stat(path); err != nil {
			continue
		}
		if err := os.WriteFile(marker, nil, 0o600); err != nil {
			slog.Warn("could not mark attachment as sent", "session", sessionID, "error", err)
		}
	}
}

// SentIn reports whether sessionID's prompt named the held file at path.
func SentIn(path, sessionID string) bool {
	for _, marker := range []string{filepath.Join(filepath.Dir(path), SentMarker+sessionID), path + SentMarker + sessionID} {
		if _, err := os.Stat(marker); err == nil {
			return true
		}
	}
	return false
}

// SweepHeldFiles removes entries of a holding directory that were never sent
// and are stale, or whose chats are all gone. An entry is one upload's
// directory or one paste file.
func SweepHeldFiles(dir string, sessionExists func(string) bool) {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return
	}
	for _, entry := range entries {
		if strings.Contains(entry.Name(), SentMarker) && !entry.IsDir() {
			continue
		}
		path := filepath.Join(dir, entry.Name())
		var markers []string
		if entry.IsDir() {
			markers, _ = filepath.Glob(filepath.Join(path, SentMarker+"*"))
		} else {
			markers, _ = filepath.Glob(path + SentMarker + "*")
		}
		if len(markers) == 0 {
			info, err := entry.Info()
			if err != nil || time.Since(info.ModTime()) <= unsentStaleAfter {
				continue
			}
		} else if anyChatExists(markers, sessionExists) {
			continue
		}
		_ = os.RemoveAll(path)
		for _, marker := range markers {
			_ = os.Remove(marker)
		}
	}
}

func anyChatExists(markers []string, sessionExists func(string) bool) bool {
	for _, marker := range markers {
		name := filepath.Base(marker)
		id := name[strings.LastIndex(name, SentMarker)+len(SentMarker):]
		if sessionExists == nil || sessionExists(id) {
			return true
		}
	}
	return false
}
