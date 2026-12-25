// Recursive filesystem watcher with per-path debouncing, built on fsnotify (which
// needs per-directory watch registration).
package fs

import (
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
	"github.com/fsnotify/fsnotify"
)

type FsWatchService struct {
	mu       sync.Mutex
	watcher  *fsnotify.Watcher
	watched  map[string]bool
	gitMeta  map[string]string // watched git dir -> project path filter
	debounce map[string]pendingEmit
	subs     map[chan types.FsChangeEvent]string // chan -> project path filter
	closed   bool
	// rescanning is true while a rescan is waiting to run.
	rescanning bool

	// roots are the project paths callers asked to watch; watched also holds
	// every subdirectory under them, so it must not be used to find a project.
	roots map[string]bool
	// versions bumps per project on every non-ignored change so listing
	// caches drop as soon as anything under that project changes. Entries
	// outlive a release so a re-watched project never reuses an old number.
	versions map[string]uint64
	// release timers drop a project's watches once nobody has used it for
	// idleRelease; every subdirectory watch costs an inotify/kqueue handle.
	release     map[string]*time.Timer
	idleRelease time.Duration
}

const defaultIdleRelease = 2 * time.Minute

const (
	emitDebounce = 300 * time.Millisecond
	// emitMaxWait caps the debounce, so a file written all the time (a log, a
	// build) cannot hold back every update of its project.
	emitMaxWait = time.Second
	// rescanDelay lets a burst that overflowed the watcher settle first.
	rescanDelay = 500 * time.Millisecond
)

type pendingEmit struct {
	timer    *time.Timer
	deadline time.Time
}

// SetIdleRelease changes how long an unsubscribed project keeps its watches.
func (s *FsWatchService) SetIdleRelease(d time.Duration) {
	s.mu.Lock()
	s.idleRelease = d
	s.mu.Unlock()
}

// Version returns a counter that increases whenever a non-ignored path under
// projectPath changes. A cached listing taken at version N is still valid
// while Version(projectPath) == N.
func (s *FsWatchService) Version(projectPath string) uint64 {
	abs, err := filepath.Abs(projectPath)
	if err != nil {
		abs = projectPath
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.versions[abs]
}

func NewFsWatchService() (*FsWatchService, error) {
	w, err := fsnotify.NewWatcher()
	if err != nil {
		return nil, err
	}
	s := &FsWatchService{
		watcher:  w,
		watched:  make(map[string]bool),
		gitMeta:  make(map[string]string),
		debounce: make(map[string]pendingEmit),
		subs:     make(map[chan types.FsChangeEvent]string),

		roots:       make(map[string]bool),
		versions:    make(map[string]uint64),
		release:     make(map[string]*time.Timer),
		idleRelease: defaultIdleRelease,
	}
	go func() {
		defer crashreport.Recover()
		s.loop()
	}()
	return s, nil
}

func (s *FsWatchService) loop() {
	for {
		select {
		case event, ok := <-s.watcher.Events:
			if !ok {
				return
			}
			s.handleEvent(event)
		case err, ok := <-s.watcher.Errors:
			if !ok {
				return
			}
			// fsnotify delivers nothing more until its error is read, and an
			// overflow means changes were lost without a trace.
			slog.Warn("file watcher error, rescanning", "error", err)
			s.scheduleRescan()
		}
	}
}

func (s *FsWatchService) handleEvent(event fsnotify.Event) {
	if event.Op&(fsnotify.Write|fsnotify.Create|fsnotify.Remove|fsnotify.Rename) == 0 {
		return
	}
	// Git metadata (HEAD/index/branch refs) bypasses the ignore rules:
	// .git is ignored as a tree, but these paths record commits,
	// checkouts, and branch switches the status views must reflect.
	if project, ok := s.gitProjectFor(event.Name); ok {
		s.scheduleEmit(project, event.Name)
		return
	}
	if event.Op&(fsnotify.Remove|fsnotify.Rename) != 0 {
		s.forgetDir(event.Name, event.Op&fsnotify.Rename != 0)
	}
	// Ignore rules apply to paths relative to the project root, so
	// absolute paths through ignored ancestors (e.g. /tmp) don't get
	// filtered.
	var projects []string
	for _, projectPath := range s.projectsFor(event.Name) {
		if !utils.IsPathIgnored(strings.TrimPrefix(event.Name, projectPath+"/")) {
			projects = append(projects, projectPath)
		}
	}
	if len(projects) == 0 {
		return
	}
	// New directories get their own watches for recursion.
	if event.Op&fsnotify.Create != 0 {
		if info, err := os.Stat(event.Name); err == nil && info.IsDir() {
			s.addDirRecursive(event.Name, false)
		}
	}
	for _, projectPath := range projects {
		s.mu.Lock()
		s.versions[projectPath]++
		s.mu.Unlock()
		s.scheduleEmit(projectPath, event.Name)
	}
}

// forgetDir drops a deleted or moved directory and everything under it, so a
// directory made again at the same path gets a watch of its own.
func (s *FsWatchService) forgetDir(path string, moved bool) {
	s.mu.Lock()
	if !s.watched[path] {
		s.mu.Unlock()
		return
	}
	var drop []string
	for dir := range s.watched {
		if dir == path || strings.HasPrefix(dir, path+"/") {
			drop = append(drop, dir)
			delete(s.watched, dir)
		}
	}
	s.mu.Unlock()
	// The OS ends the watch of a deleted directory; a moved one keeps it.
	if moved {
		for _, dir := range drop {
			_ = s.watcher.Remove(dir)
		}
	}
}

// scheduleRescan walks every project again after changes were lost. It runs off
// the event loop, which has to keep reading or the queue overflows again.
func (s *FsWatchService) scheduleRescan() {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.rescanning || s.closed {
		return
	}
	s.rescanning = true
	time.AfterFunc(rescanDelay, func() {
		defer crashreport.Recover()
		s.mu.Lock()
		s.rescanning = false
		if s.closed {
			s.mu.Unlock()
			return
		}
		roots := make([]string, 0, len(s.roots))
		for root := range s.roots {
			roots = append(roots, root)
		}
		s.mu.Unlock()
		for _, root := range roots {
			s.addDirRecursive(root, true)
			s.mu.Lock()
			s.versions[root]++
			s.mu.Unlock()
			s.scheduleEmit(root, root)
		}
	})
}

// projectsFor returns every watched project root containing eventPath. The
// old lookup scanned s.watched, which also holds every subdirectory, so a
// nested event could be attributed to a subdirectory "project" nobody had
// subscribed to and was silently dropped. Nested roots all get notified.
func (s *FsWatchService) projectsFor(eventPath string) []string {
	s.mu.Lock()
	defer s.mu.Unlock()
	var out []string
	for root := range s.roots {
		if eventPath == root || strings.HasPrefix(eventPath, root+"/") {
			out = append(out, root)
		}
	}
	return out
}

func (s *FsWatchService) scheduleEmit(projectPath, eventPath string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if pending, ok := s.debounce[projectPath]; ok {
		if wait := min(emitDebounce, time.Until(pending.deadline)); wait > 0 {
			pending.timer.Reset(wait)
		}
		return
	}
	timer := time.AfterFunc(emitDebounce, func() {
		s.mu.Lock()
		delete(s.debounce, projectPath)
		subs := make([]chan types.FsChangeEvent, 0)
		for ch, filter := range s.subs {
			if filter == projectPath {
				subs = append(subs, ch)
			}
		}
		s.mu.Unlock()
		evt := types.FsChangeEvent{Type: "fsChange", ProjectPath: projectPath, EventPath: eventPath}
		for _, ch := range subs {
			select {
			case ch <- evt:
			default: // slow subscriber: drop instead of blocking the watcher
			}
		}
	})
	s.debounce[projectPath] = pendingEmit{timer: timer, deadline: time.Now().Add(emitMaxWait)}
}

// addDirRecursive watches root and its directories. force adds them again even
// when they are already known, for a rescan that cannot trust its records.
func (s *FsWatchService) addDirRecursive(root string, force bool) {
	s.mu.Lock()
	w := s.watcher
	s.mu.Unlock()
	_ = filepath.WalkDir(root, func(path string, d os.DirEntry, err error) error {
		if err != nil || !d.IsDir() {
			return nil
		}
		if utils.IsPathIgnored(d.Name()) {
			if path != root {
				return filepath.SkipDir
			}
		}
		s.mu.Lock()
		add := force || !s.watched[path]
		if add {
			s.watched[path] = true
		}
		s.mu.Unlock()
		if add && w.Add(path) != nil {
			s.mu.Lock()
			delete(s.watched, path)
			s.mu.Unlock()
		}
		return nil
	})
}

// Watch ensures a recursive watcher exists for the project path.
func (s *FsWatchService) Watch(projectPath string) {
	abs, err := filepath.Abs(projectPath)
	if err != nil {
		return
	}
	s.mu.Lock()
	// A root whose folder was deleted and made again has lost its watch.
	already := s.roots[abs] && s.watched[abs]
	s.roots[abs] = true
	s.touchLocked(abs)
	s.mu.Unlock()
	if !already {
		s.addDirRecursive(abs, false)
	}
	s.watchGitMeta(abs)
}

// touchLocked restarts the idle-release countdown for root when nobody is
// subscribed to it. Callers hold s.mu.
func (s *FsWatchService) touchLocked(root string) {
	if t, ok := s.release[root]; ok {
		t.Stop()
		delete(s.release, root)
	}
	if s.closed || s.hasSubscriberLocked(root) {
		return
	}
	s.release[root] = time.AfterFunc(s.idleRelease, func() { s.releaseIfIdle(root) })
}

func (s *FsWatchService) hasSubscriberLocked(root string) bool {
	for _, filter := range s.subs {
		if filter == root {
			return true
		}
	}
	return false
}

// releaseIfIdle drops root's watches unless it has subscribers again, and
// keeps any directory another watched root still covers.
func (s *FsWatchService) releaseIfIdle(root string) {
	s.mu.Lock()
	delete(s.release, root)
	if s.closed || !s.roots[root] || s.hasSubscriberLocked(root) {
		s.mu.Unlock()
		return
	}
	delete(s.roots, root)
	s.versions[root]++
	var drop []string
	for dir := range s.watched {
		if dir != root && !strings.HasPrefix(dir, root+"/") {
			continue
		}
		covered := false
		for other := range s.roots {
			if dir == other || strings.HasPrefix(dir, other+"/") {
				covered = true
				break
			}
		}
		if !covered {
			drop = append(drop, dir)
			delete(s.watched, dir)
		}
	}
	for dir, project := range s.gitMeta {
		if project == root {
			drop = append(drop, dir)
			delete(s.gitMeta, dir)
		}
	}
	w := s.watcher
	s.mu.Unlock()
	for _, dir := range drop {
		_ = w.Remove(dir)
	}
}

// WatchedDirCount reports how many directories currently hold a watch.
func (s *FsWatchService) WatchedDirCount() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return len(s.watched) + len(s.gitMeta)
}

// gitProjectFor maps a git-metadata event back to its project, so worktree
// commits (recorded outside the worktree dir) still notify the right view.
func (s *FsWatchService) gitProjectFor(eventPath string) (string, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for dir, project := range s.gitMeta {
		if eventPath == dir || strings.HasPrefix(eventPath, dir+"/") {
			return project, true
		}
	}
	return "", false
}

// watchGitMeta registers non-recursive watches on a repo's git metadata
// dirs: the git dir itself (HEAD/index rewrites) and refs/heads (branch
// updates). Resolves worktree .git pointer files to the real git dir.
func (s *FsWatchService) watchGitMeta(projectAbs string) {
	gitDir := filepath.Join(projectAbs, ".git")
	if info, err := os.Stat(gitDir); err != nil || !info.IsDir() {
		// Worktree (or submodule): .git is a pointer file.
		data, err := os.ReadFile(gitDir)
		if err != nil {
			return
		}
		line := strings.TrimSpace(string(data))
		const prefix = "gitdir: "
		if !strings.HasPrefix(line, prefix) {
			return
		}
		target := strings.TrimSpace(strings.TrimPrefix(line, prefix))
		if !filepath.IsAbs(target) {
			target = filepath.Join(projectAbs, target)
		}
		gitDir = target
	}
	s.mu.Lock()
	w := s.watcher
	s.mu.Unlock()
	for _, dir := range []string{gitDir, filepath.Join(gitDir, "refs", "heads")} {
		if st, err := os.Stat(dir); err != nil || !st.IsDir() {
			continue
		}
		s.mu.Lock()
		_, seen := s.gitMeta[dir]
		if !seen {
			s.gitMeta[dir] = projectAbs
		}
		s.mu.Unlock()
		if !seen {
			_ = w.Add(dir)
		}
	}
}

// Subscribe returns a channel receiving change events for projectPath.
func (s *FsWatchService) Subscribe(projectPath string) chan types.FsChangeEvent {
	ch := make(chan types.FsChangeEvent, 64)
	if abs, err := filepath.Abs(projectPath); err == nil {
		projectPath = abs
	}
	s.mu.Lock()
	s.subs[ch] = projectPath
	if t, ok := s.release[projectPath]; ok {
		t.Stop()
		delete(s.release, projectPath)
	}
	s.mu.Unlock()
	return ch
}

func (s *FsWatchService) Unsubscribe(ch chan types.FsChangeEvent) {
	s.mu.Lock()
	root := s.subs[ch]
	delete(s.subs, ch)
	if s.roots[root] {
		s.touchLocked(root)
	}
	s.mu.Unlock()
}

func (s *FsWatchService) Close() {
	s.mu.Lock()
	s.closed = true
	for _, t := range s.release {
		t.Stop()
	}
	s.mu.Unlock()
	s.watcher.Close()
}
