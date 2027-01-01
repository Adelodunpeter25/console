// Database manager: one reusable connector for the global index DB plus a
// cache of per-session connections. Holds no business logic — services
// call Session()/Global() and run their own SQL.
package db

import (
	"context"
	"database/sql"
	"fmt"
	"os"
	"path/filepath"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
	_ "modernc.org/sqlite"
)

const maxCachedSessionDBs = 64

type DB struct {
	storageDir string
	global     *sql.DB
	// globalRead serves reads alongside the single writer. It is global
	// itself for an in-memory database, which a second pool could not see.
	globalRead *sql.DB

	mu         sync.Mutex
	sessionDBs map[string]*sql.DB
	// opening holds a channel per session database being opened, closed when
	// that is over. Opening runs outside mu, so a slow one holds up only the
	// callers that want the same chat.
	opening map[string]chan struct{}
	order   []string
	isBusy  func(sessionID string) bool
	// A cached "" is a known session with no project; a missing key is an
	// unknown session or one whose project id has never been resolved.
	projectIDs map[string]string
}

type OpenOptions struct {
	// Path overrides the global DB path (":memory:" for tests).
	Path string
	// StorageDir overrides the storage root; empty uses the resolved
	// console storage dir.
	StorageDir string
}

func Open(opts OpenOptions) (*DB, error) {
	storageDir := opts.StorageDir
	if storageDir == "" {
		if opts.Path == ":memory:" {
			tmp, err := os.MkdirTemp("", "console-storage-")
			if err != nil {
				return nil, err
			}
			storageDir = tmp
		} else {
			storageDir = utils.ConsoleStorageDir()
		}
	}

	globalPath := opts.Path
	if globalPath == "" {
		if opts.StorageDir != "" {
			// A caller that named a storage directory (pairing for the running
			// daemon) must read and write that directory's database, not the
			// CLI process's current mode.
			globalPath = filepath.Join(opts.StorageDir, "console-global.db")
		} else {
			globalPath = utils.GlobalDBPath()
		}
	}
	if dir := filepath.Dir(globalPath); dir != "." && dir != "/" {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return nil, err
		}
	}

	global, err := openConnector(globalPath, globalPragmas)
	if err != nil {
		return nil, err
	}
	if err := InitGlobalDB(global); err != nil {
		global.Close()
		return nil, fmt.Errorf("init global db: %w", err)
	}
	globalRead := global
	if globalPath != ":memory:" {
		if globalRead, err = openReadPool(globalPath); err != nil {
			global.Close()
			return nil, err
		}
	}

	return &DB{
		storageDir: storageDir,
		global:     global,
		globalRead: globalRead,
		sessionDBs: make(map[string]*sql.DB),
		opening:    make(map[string]chan struct{}),
		projectIDs: make(map[string]string),
	}, nil
}

const (
	// 16 MB page cache: the global index is read on nearly every request.
	globalPragmas = "&_pragma=cache_size(-16000)"
	// Session databases keep the default cache, as up to 64 stay open.
	sessionPragmas = "&_pragma=mmap_size(67108864)"
	readPoolSize   = 4
)

func openConnector(path, pragmas string) (*sql.DB, error) {
	// WAL + NORMAL keeps consistency across crashes without a WAL sync on
	// every message commit. Journal mode is persistent; the other pragmas are
	// applied on every connection this driver opens.
	dsn := "file:" + path + "?_pragma=busy_timeout(5000)&_pragma=foreign_keys(1)&_pragma=synchronous(NORMAL)&_pragma=journal_mode(WAL)&_pragma=temp_store(MEMORY)" + pragmas
	conn, err := sql.Open("sqlite", dsn)
	if err != nil {
		return nil, err
	}
	// Single connection serializes writers, matching Bun's single-threaded
	// access and avoiding SQLITE_BUSY across goroutines.
	conn.SetMaxOpenConns(1)
	return conn, nil
}

// openReadPool opens query-only connections: WAL lets them read while the
// single writer commits, so a list never queues behind a run's writes.
func openReadPool(path string) (*sql.DB, error) {
	dsn := "file:" + path + "?_pragma=busy_timeout(5000)&_pragma=query_only(1)&_pragma=temp_store(MEMORY)" + globalPragmas
	conn, err := sql.Open("sqlite", dsn)
	if err != nil {
		return nil, err
	}
	conn.SetMaxOpenConns(readPoolSize)
	conn.SetMaxIdleConns(readPoolSize)
	return conn, nil
}

// closeOptimized closes a connection after letting SQLite refresh the query
// planner statistics its recent queries asked for.
func closeOptimized(conn *sql.DB) {
	// Callers hold d.mu; a connection still in use must not stall them.
	ctx, cancel := context.WithTimeout(context.Background(), 100*time.Millisecond)
	_, _ = conn.ExecContext(ctx, `PRAGMA optimize`)
	cancel()
	conn.Close()
}

// Global returns the shared global index database connection.
func (d *DB) Global() *sql.DB {
	return d.global
}

// GlobalRead returns a pool for reads of the global index that need not
// see a transaction still open on Global.
func (d *DB) GlobalRead() *sql.DB {
	return d.globalRead
}

func (d *DB) StorageDir() string {
	return d.storageDir
}

// ProjectIDFromCache returns a resolved session's project id. ok is false
// when there is no entry, so an empty project id still counts as a hit.
func (d *DB) ProjectIDFromCache(sessionID string) (string, bool) {
	d.mu.Lock()
	defer d.mu.Unlock()
	id, ok := d.projectIDs[sessionID]
	return id, ok
}

// CacheProjectID remembers a known session's normalized project id.
func (d *DB) CacheProjectID(sessionID, projectID string) {
	d.mu.Lock()
	defer d.mu.Unlock()
	if d.projectIDs == nil {
		d.projectIDs = make(map[string]string)
	}
	d.projectIDs[sessionID] = projectID
}

// InvalidateProjectIDCache drops a cached id after the session row is
// deleted or its project changes. Deleting a key is safe when absent.
func (d *DB) InvalidateProjectIDCache(sessionID string) {
	d.mu.Lock()
	defer d.mu.Unlock()
	delete(d.projectIDs, sessionID)
}

// SetBusyCheck configures a probe that reports whether a session is actively
// executing a turn or background work. Active sessions are spared from cache eviction.
func (d *DB) SetBusyCheck(fn func(sessionID string) bool) {
	d.mu.Lock()
	defer d.mu.Unlock()
	d.isBusy = fn
}

func (d *DB) touchLocked(sessionID string) {
	for i, id := range d.order {
		if id == sessionID {
			d.order = append(append(d.order[:i], d.order[i+1:]...), sessionID)
			return
		}
	}
	d.order = append(d.order, sessionID)
}

func (d *DB) removeOrderLocked(sessionID string) {
	for i, id := range d.order {
		if id == sessionID {
			d.order = append(d.order[:i], d.order[i+1:]...)
			return
		}
	}
}

func (d *DB) evictLocked() {
	if len(d.sessionDBs) < maxCachedSessionDBs {
		return
	}
	victimIdx := -1
	for i, id := range d.order {
		if d.isBusy == nil || !d.isBusy(id) {
			victimIdx = i
			break
		}
	}
	if victimIdx < 0 {
		return
	}
	victimID := d.order[victimIdx]
	d.order = append(d.order[:victimIdx], d.order[victimIdx+1:]...)
	if cached, ok := d.sessionDBs[victimID]; ok {
		closeOptimized(cached)
		delete(d.sessionDBs, victimID)
	}
}

// Session returns the cached connection for a session, opening and
// initializing it on first use. projectID == "" means a scratch session.
func (d *DB) Session(sessionID, projectID string) (*sql.DB, error) {
	conn, _, err := d.session(sessionID, projectID, true)
	return conn, err
}

// SessionOnce is Session for a read that visits many chats once: a chat that is
// not open yet does not take the place of one in use, and release closes it.
func (d *DB) SessionOnce(sessionID, projectID string) (conn *sql.DB, release func(), err error) {
	// Opening would create the file, bringing back a chat deleted meanwhile.
	if path := d.sessionPath(sessionID, projectID); path != ":memory:" {
		if _, err := os.Stat(path); err != nil {
			return nil, nil, err
		}
	}
	conn, cached, err := d.session(sessionID, projectID, d.storageDir == ":memory:")
	if err != nil {
		return nil, nil, err
	}
	if cached {
		return conn, func() {}, nil
	}
	return conn, func() { conn.Close() }, nil
}

func (d *DB) session(sessionID, projectID string, keep bool) (conn *sql.DB, cached bool, err error) {
	d.mu.Lock()
	d.waitOpenLocked(sessionID)
	if conn, ok := d.sessionDBs[sessionID]; ok {
		if keep {
			d.touchLocked(sessionID)
		}
		d.mu.Unlock()
		return conn, true, nil
	}
	done := make(chan struct{})
	d.opening[sessionID] = done
	d.mu.Unlock()

	conn, err = d.openSession(sessionID, projectID)

	d.mu.Lock()
	defer d.mu.Unlock()
	delete(d.opening, sessionID)
	close(done)
	if err != nil || !keep {
		return conn, false, err
	}
	d.evictLocked()
	d.sessionDBs[sessionID] = conn
	d.order = append(d.order, sessionID)
	return conn, true, nil
}

// waitOpenLocked returns, with mu held, once nobody is opening the session.
func (d *DB) waitOpenLocked(sessionID string) {
	for {
		done, busy := d.opening[sessionID]
		if !busy {
			return
		}
		d.mu.Unlock()
		<-done
		d.mu.Lock()
	}
}

// OpenSessionFile opens a session database that is not in its place yet, such as
// one that came from another server, and brings it up to date.
func OpenSessionFile(path string) (*sql.DB, error) {
	conn, err := openConnector(path, sessionPragmas)
	if err != nil {
		return nil, err
	}
	if err := InitSessionDB(conn); err != nil {
		conn.Close()
		return nil, err
	}
	return conn, nil
}

func (d *DB) sessionPath(sessionID, projectID string) string {
	switch {
	case d.storageDir == ":memory:":
		return ":memory:"
	case projectID != "":
		return utils.SessionDBPath(d.storageDir, projectID, sessionID)
	default:
		return utils.ScratchSessionDBPath(d.storageDir, sessionID)
	}
}

func (d *DB) openSession(sessionID, projectID string) (*sql.DB, error) {
	path := d.sessionPath(sessionID, projectID)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil && path != ":memory:" {
		return nil, err
	}
	conn, err := openConnector(path, sessionPragmas)
	if err != nil {
		return nil, err
	}
	if err := InitSessionDB(conn); err != nil {
		conn.Close()
		return nil, fmt.Errorf("init session db %s: %w", sessionID, err)
	}
	return conn, nil
}

// CloseSession drops a cached session connection (used before file ops
// such as project deletion).
func (d *DB) CloseSession(sessionID string) {
	d.mu.Lock()
	defer d.mu.Unlock()
	// A connection still being opened would otherwise outlive this call and
	// keep the file the caller is about to move or delete.
	d.waitOpenLocked(sessionID)
	d.removeOrderLocked(sessionID)
	if conn, ok := d.sessionDBs[sessionID]; ok {
		closeOptimized(conn)
		delete(d.sessionDBs, sessionID)
	}
}

// Close closes the global DB and every cached session DB.
func (d *DB) Close() {
	d.mu.Lock()
	defer d.mu.Unlock()
	for id, conn := range d.sessionDBs {
		closeOptimized(conn)
		delete(d.sessionDBs, id)
	}
	d.order = nil
	if d.globalRead != d.global {
		d.globalRead.Close()
	}
	closeOptimized(d.global)
}
