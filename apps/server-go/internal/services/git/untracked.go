package git

import (
	"bytes"
	"io"
	"os"
	"path/filepath"
	"time"
)

const (
	// lineCountMaxBytes is the largest new file whose lines are counted; past
	// it the row shows no count rather than reading a huge log on every edit.
	lineCountMaxBytes = 64 << 20
	// lineCountMaxRepos bounds how many checkouts keep their counts.
	lineCountMaxRepos = 16
	// gitBinarySniff is how much of a file git looks at for a NUL byte.
	gitBinarySniff = 8000
)

type lineCount struct {
	size  int64
	mtime time.Time
	lines int64
}

// untrackedLineCounts returns the added-line count of every untracked file as
// `git diff --numstat` would report it. It reads the files itself: git compares
// whole directories, ignored files included, and needs one process per file at
// the repo root. Unchanged files are not read again on the next refresh.
func (s *GitService) untrackedLineCounts(repoPath string, untracked []string) map[string]int64 {
	s.mu.Lock()
	known := s.lineCounts[repoPath]
	s.mu.Unlock()

	counts := make(map[string]int64, len(untracked))
	next := make(map[string]lineCount, len(untracked))
	for _, path := range untracked {
		full := filepath.Join(repoPath, path)
		info, err := os.Lstat(full)
		if err != nil {
			continue
		}
		// A symlink's content is its target, one line without a newline.
		if info.Mode()&os.ModeSymlink != 0 {
			counts[path] = 1
			continue
		}
		if !info.Mode().IsRegular() || info.Size() == 0 || info.Size() > lineCountMaxBytes {
			continue
		}
		entry, ok := known[path]
		if !ok || entry.size != info.Size() || !entry.mtime.Equal(info.ModTime()) {
			lines, err := countLines(full)
			if err != nil {
				continue
			}
			entry = lineCount{size: info.Size(), mtime: info.ModTime(), lines: lines}
		}
		next[path] = entry
		counts[path] = entry.lines
	}

	s.mu.Lock()
	defer s.mu.Unlock()
	if len(next) == 0 {
		delete(s.lineCounts, repoPath)
		return counts
	}
	if _, ok := s.lineCounts[repoPath]; !ok && len(s.lineCounts) >= lineCountMaxRepos {
		clear(s.lineCounts)
	}
	s.lineCounts[repoPath] = next
	return counts
}

// countLines counts lines the way git does: a last line without a newline
// counts, and a binary file has none.
func countLines(path string) (int64, error) {
	f, err := os.Open(path)
	if err != nil {
		return 0, err
	}
	defer f.Close()
	buf := make([]byte, 64<<10)
	var lines int64
	last := byte('\n')
	for first := true; ; first = false {
		n, err := io.ReadFull(f, buf)
		chunk := buf[:n]
		if first && bytes.IndexByte(chunk[:min(n, gitBinarySniff)], 0) >= 0 {
			return 0, nil
		}
		if n > 0 {
			lines += int64(bytes.Count(chunk, []byte{'\n'}))
			last = chunk[n-1]
		}
		if err == io.EOF || err == io.ErrUnexpectedEOF {
			break
		}
		if err != nil {
			return 0, err
		}
	}
	if last != '\n' {
		lines++
	}
	return lines, nil
}
