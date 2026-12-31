// Localhost port discovery: observe terminal and job output for localhost
// URLs, probe liveness, track which ports are forwarded and reap dead
// entries. Public URLs come from the tunnel (see SetURLFunc).
package terminal

import (
	"context"
	"fmt"
	"github.com/MoeForge/moego/regexp"
	"log/slog"
	"net"
	"os"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

const (
	probeTimeout      = 2 * time.Second
	maxParallelProbes = 32
	// How long Forward waits for a new port's public URL.
	urlWait = 10 * time.Second
	// A candidate (host:port) is well under this, so the carried partial line
	// only needs its last bytes. Without a cap, output with no newline (a
	// \r progress bar) grows the tail and rescans it on every read.
	maxLineTailBytes = 512
	// Printed addresses come in bursts; they share one look at the processes.
	ownedPortsTTL = time.Second
	// serverMarkEnv names, in the environment of everything a terminal, job or
	// script starts, the server that started it.
	serverMarkEnv = "CONSOLE_STARTED_BY"
)

var (
	candidatePattern = regexp.MustCompile(`(?i)(?:https?://)?(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1\]|\d{1,3}(?:\.\d{1,3}){3})(?::|\s*:\s*)(\d{1,5})`)
	osc8Pattern      = regexp.MustCompile("\x1b]8;[^\x1b\x07]*?(?:\x07|\x1b\\\\)([\\s\\S]*?)\x1b]8;[^\x1b\x07]*?(?:\x07|\x1b\\\\)")
	oscPattern       = regexp.MustCompile("\x1b][^\x07]*(?:\x07|\x1b\\\\)")
	csiPattern       = regexp.MustCompile("\x1b\\[[0-?]*[ -/]*[@-~]")
)

type PortOwner struct {
	Kind string // terminal | job
	ID   string
}

type portEntry struct {
	Port      int
	Owner     *PortOwner
	Manual    bool
	ProjectID string
}

type PortRegistry struct {
	mu         sync.Mutex
	entries    map[int]*portEntry
	probing    map[int]bool
	ownerBuf   map[string]string
	ownerEpoch map[string]int
	urlFor     func(port int) string
	reaping    bool
	closed     bool
	reserved   map[int]bool
	nonHTTP    map[int]time.Time
	// Ports the user removed: auto-detection skips them until forwarded by hand.
	dismissed     map[int]bool
	dismissedPath string
	serverMark    string

	ownedMu sync.Mutex
	owned   map[int]bool
	ownedAt time.Time
}

func NewPortRegistry() *PortRegistry {
	return &PortRegistry{
		entries:    make(map[int]*portEntry),
		probing:    make(map[int]bool),
		ownerBuf:   make(map[string]string),
		ownerEpoch: make(map[string]int),
		reserved:   make(map[int]bool),
		nonHTTP:    make(map[int]time.Time),
		dismissed:  make(map[int]bool),
	}
}

// SetServer sets the mark that tells this server's processes from another's.
// It must stay the same across restarts, and be set before anything is started.
func (r *PortRegistry) SetServer(mark string) {
	// A server started from another one's terminal inherits that one's mark,
	// and would pass it on to its browsers and other helpers.
	_ = os.Unsetenv(serverMarkEnv)
	r.mu.Lock()
	r.serverMark = mark
	r.mu.Unlock()
}

// MarkEnv marks a command's environment as started by this server, which is
// what makes its ports eligible for automatic forwarding.
func (r *PortRegistry) MarkEnv(env []string) []string {
	if r == nil {
		return env
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	return append(env, serverMarkEnv+"="+r.serverMark)
}

// startedPorts returns the listening ports of processes this server started.
func (r *PortRegistry) startedPorts() map[int]bool {
	r.mu.Lock()
	mark := r.serverMark
	r.mu.Unlock()
	r.ownedMu.Lock()
	defer r.ownedMu.Unlock()
	if time.Since(r.ownedAt) >= ownedPortsTTL {
		r.owned = ownedPorts(mark)
		r.ownedAt = time.Now()
	}
	return r.owned
}

// SetURLFunc sets how a forwarded port is turned into the public URL clients
// open. It returns "" until the port's link is connected.
func (r *PortRegistry) SetURLFunc(fn func(port int) string) {
	r.mu.Lock()
	r.urlFor = fn
	r.mu.Unlock()
	r.notify()
}

// URLsChanged tells clients that a forwarded port's public URL changed.
func (r *PortRegistry) URLsChanged() { r.notify() }

// sanitizeTerminalOutput strips CSI/OSC sequences and expands OSC-8
// hyperlinks so piped vite URLs survive.
func sanitizeTerminalOutput(text string) string {
	return csiPattern.ReplaceAllString(oscPattern.ReplaceAllString(
		osc8Pattern.ReplaceAllString(text, "$1 "), ""), "")
}

// ObserveOutput scans output for localhost port candidates and registers
// listening ones. owner identifies the terminal or job emitting it.
func (r *PortRegistry) ObserveOutput(owner PortOwner, text, projectID string) {
	key := owner.Kind + ":" + owner.ID
	r.mu.Lock()
	combined := r.ownerBuf[key] + sanitizeTerminalOutput(text)
	lines := strings.Split(combined, "\n")
	tail := lines[len(lines)-1]
	if len(tail) > maxLineTailBytes {
		tail = tail[len(tail)-maxLineTailBytes:]
	}
	r.ownerBuf[key] = tail
	r.mu.Unlock()

	candidates := make(map[int]bool)
	for _, line := range lines {
		for _, match := range candidatePattern.FindAllStringSubmatch(line, -1) {
			port, _ := strconv.Atoi(match[1])
			if port >= 1024 && port <= 65535 {
				candidates[port] = true
			}
		}
	}
	for port := range candidates {
		r.registerDetected(port, owner, projectID)
	}
}

// DialLoopback connects to a local port on IPv4 or IPv6 loopback.
// Newer Node/Vite builds bind [::1] while older ones bind 127.0.0.1.
func DialLoopback(port int, timeout time.Duration) (net.Conn, error) {
	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()
	return DialLoopbackContext(ctx, port)
}

// DialLoopbackContext connects to a local port on IPv4 or IPv6 loopback.
func DialLoopbackContext(ctx context.Context, port int) (net.Conn, error) {
	var d net.Dialer
	p := strconv.Itoa(port)
	conn, err := d.DialContext(ctx, "tcp", net.JoinHostPort("127.0.0.1", p))
	if err == nil {
		return conn, nil
	}
	conn6, err6 := d.DialContext(ctx, "tcp", net.JoinHostPort("::1", p))
	if err6 == nil {
		return conn6, nil
	}
	return nil, err
}

func isListening(port int) bool {
	conn, err := DialLoopback(port, probeTimeout)
	if err != nil {
		return false
	}
	conn.Close()
	return true
}

// probePorts runs probe on every port side by side, so one slow port can't
// hold up the rest, and returns the answers in the order of ports.
func probePorts(ports []int, probe func(int) bool) []bool {
	out := make([]bool, len(ports))
	slots := make(chan struct{}, maxParallelProbes)
	var wg sync.WaitGroup
	for i, port := range ports {
		slots <- struct{}{}
		wg.Add(1)
		go func() {
			defer wg.Done()
			defer func() { <-slots }()
			out[i] = probe(port)
		}()
	}
	wg.Wait()
	return out
}

func (r *PortRegistry) registerDetected(port int, owner PortOwner, projectID string) {
	key := owner.Kind + ":" + owner.ID
	r.mu.Lock()
	if r.closed || r.probing[port] {
		r.mu.Unlock()
		return
	}
	if _, exists := r.entries[port]; exists {
		r.mu.Unlock()
		return
	}
	epoch := r.ownerEpoch[key]
	r.probing[port] = true
	r.mu.Unlock()

	go func() {
		defer crashreport.Recover()
		defer func() {
			r.mu.Lock()
			delete(r.probing, port)
			r.mu.Unlock()
		}()
		// Retry briefly in case the process logged its URL right before binding.
		const maxAttempts = 10
		for attempt := 0; attempt < maxAttempts; attempt++ {
			r.mu.Lock()
			stale := r.closed || r.ownerEpoch[key] != epoch
			_, exists := r.entries[port]
			r.mu.Unlock()
			if stale || exists {
				return
			}
			// Output such as that of ss or docker ps names ports of others.
			if (!canTellOwner || r.startedPorts()[port]) && isListening(port) {
				if isPortLink(port) {
					return
				}
				r.mu.Lock()
				stale = r.closed || r.ownerEpoch[key] != epoch
				r.mu.Unlock()
				if stale {
					return
				}
				_, _ = r.createEntry(port, &PortOwner{Kind: owner.Kind, ID: owner.ID}, false, projectID)
				return
			}
			time.Sleep(200 * time.Millisecond)
		}
	}()
}

// Forward manually registers a listening port.
func (r *PortRegistry) Forward(port int, projectID string) (types.ClientPort, error) {
	if port < 1024 || port > 65535 {
		return types.ClientPort{}, fmt.Errorf("Port must be between 1024 and 65535.")
	}
	if !isListening(port) {
		return types.ClientPort{}, fmt.Errorf("Port %d is not listening on 127.0.0.1.", port)
	}
	r.setDismissed(port, false)
	r.mu.Lock()
	existing := r.entries[port]
	r.mu.Unlock()
	if existing != nil {
		if existing.ProjectID == "" && projectID != "" {
			r.mu.Lock()
			existing.ProjectID = projectID
			r.mu.Unlock()
			r.notify()
		}
		return r.withURL(existing), nil
	}
	entry, err := r.createEntry(port, nil, true, projectID)
	if err != nil {
		return types.ClientPort{}, err
	}
	return r.withURL(entry), nil
}

// withURL waits briefly for the link to connect: clients open the URL from the
// reply.
func (r *PortRegistry) withURL(entry *portEntry) types.ClientPort {
	r.mu.Lock()
	linked := r.urlFor != nil
	r.mu.Unlock()
	out := r.clientEntry(entry)
	for deadline := time.Now().Add(urlWait); linked && out.URL == "" && time.Now().Before(deadline); {
		time.Sleep(100 * time.Millisecond)
		out = r.clientEntry(entry)
	}
	return out
}

func (r *PortRegistry) createEntry(port int, owner *PortOwner, manual bool, projectID string) (*portEntry, error) {
	r.mu.Lock()
	if r.closed {
		r.mu.Unlock()
		return nil, fmt.Errorf("registry closed")
	}
	if existing := r.entries[port]; existing != nil {
		r.mu.Unlock()
		return existing, nil
	}
	if !manual && r.dismissed[port] {
		r.mu.Unlock()
		return nil, nil
	}
	entry := &portEntry{Port: port, Owner: owner, Manual: manual, ProjectID: projectID}
	r.entries[port] = entry
	r.mu.Unlock()
	r.notify()
	return entry, nil
}

// Forwarded lists the registered ports without probing them, for callers that
// run per request and would otherwise dial every port each time.
func (r *PortRegistry) Forwarded() []int {
	r.mu.Lock()
	defer r.mu.Unlock()
	out := make([]int, 0, len(r.entries))
	for port := range r.entries {
		out = append(out, port)
	}
	return out
}

// List probes liveness and drops dead entries.
func (r *PortRegistry) List(projectID string) []types.ClientPort {
	r.mu.Lock()
	entries := make([]*portEntry, 0, len(r.entries))
	for _, e := range r.entries {
		entries = append(entries, e)
	}
	r.mu.Unlock()
	ports := make([]int, len(entries))
	for i, e := range entries {
		ports[i] = e.Port
	}
	for i, up := range probePorts(ports, isListening) {
		if !up {
			r.Remove(ports[i], "")
		}
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	out := make([]types.ClientPort, 0)
	for _, e := range r.entries {
		if matchesProject(e.ProjectID, projectID) {
			out = append(out, r.clientEntryOf(e))
		}
	}
	sortPorts(out)
	return out
}

func (r *PortRegistry) Remove(port int, projectID string) bool {
	r.mu.Lock()
	entry := r.entries[port]
	if entry == nil {
		r.mu.Unlock()
		return false
	}
	if projectID != "" && entry.ProjectID != "" && entry.ProjectID != projectID {
		r.mu.Unlock()
		return false
	}
	delete(r.entries, port)
	r.mu.Unlock()
	r.notify()
	return true
}

// Unforward is Remove at the user's request: the port stays off until it is
// forwarded again.
func (r *PortRegistry) Unforward(port int, projectID string) bool {
	if !r.Remove(port, projectID) {
		return false
	}
	r.setDismissed(port, true)
	return true
}

// Reserve keeps a port (the API's own) out of auto-detection.
func (r *PortRegistry) Reserve(port int) {
	r.mu.Lock()
	r.reserved[port] = true
	r.mu.Unlock()
}

// Release undoes Reserve.
func (r *PortRegistry) Release(port int) {
	r.mu.Lock()
	delete(r.reserved, port)
	r.mu.Unlock()
}

// DetectListening returns listening ports worth forwarding: any port in
// 1024-65535 of a process this server started that is not already tracked.
func (r *PortRegistry) DetectListening() []int {
	ports := r.startedPorts()
	r.mu.Lock()
	defer r.mu.Unlock()
	out := make([]int, 0, len(ports))
	for p := range ports {
		if p < 1024 || r.reserved[p] || r.dismissed[p] {
			continue
		}
		if _, tracked := r.entries[p]; tracked {
			continue
		}
		if t, bad := r.nonHTTP[p]; bad && time.Since(t) < nonHTTPRetry {
			continue
		}
		out = append(out, p)
	}
	slices.Sort(out)
	return out
}

// autoForward registers newly listening HTTP servers that this server started,
// so one that is detached or silent needs no terminal output.
func (r *PortRegistry) autoForward() {
	ports := r.DetectListening()
	count := 0
	for i, web := range probePorts(ports, speaksHTTP) {
		if count >= maxAutoPerSweep {
			return
		}
		p := ports[i]
		if !web {
			r.mu.Lock()
			r.nonHTTP[p] = time.Now()
			r.mu.Unlock()
			continue
		}
		if _, err := r.createEntry(p, nil, false, ""); err != nil {
			slog.Warn("auto-forward failed", "port", p, "error", err)
			return
		}
		count++
	}
}

// RemoveOwner drops every entry owned by a terminal/job and bumps its epoch
// so in-flight probes can't resurrect them.
func (r *PortRegistry) RemoveOwner(owner PortOwner) {
	r.mu.Lock()
	doomed := make([]*portEntry, 0)
	for _, e := range r.entries {
		if e.Owner != nil && e.Owner.Kind == owner.Kind && e.Owner.ID == owner.ID {
			doomed = append(doomed, e)
		}
	}
	key := owner.Kind + ":" + owner.ID
	delete(r.ownerBuf, key)
	r.ownerEpoch[key]++
	r.mu.Unlock()
	for _, e := range doomed {
		r.Remove(e.Port, "")
	}
}

func (r *PortRegistry) CloseAll() {
	r.mu.Lock()
	ports := make([]int, 0, len(r.entries))
	for p := range r.entries {
		ports = append(ports, p)
	}
	r.closed = true
	r.mu.Unlock()
	for _, p := range ports {
		r.Remove(p, "")
	}
}

// StartReaper runs the background liveness sweep.
func (r *PortRegistry) StartReaper(interval time.Duration) {
	go func() {
		defer crashreport.Recover()
		ticker := time.NewTicker(interval)
		defer ticker.Stop()
		for range ticker.C {
			r.reap()
			r.autoForward()
		}
	}()
}

func (r *PortRegistry) reap() {
	r.mu.Lock()
	if r.reaping || len(r.entries) == 0 {
		r.mu.Unlock()
		return
	}
	r.reaping = true
	ports := make([]int, 0, len(r.entries))
	for p := range r.entries {
		ports = append(ports, p)
	}
	r.mu.Unlock()
	for i, up := range probePorts(ports, isListening) {
		if !up {
			r.Remove(ports[i], "")
		}
	}
	r.mu.Lock()
	r.reaping = false
	r.mu.Unlock()
}

func (r *PortRegistry) clientEntry(e *portEntry) types.ClientPort {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.clientEntryOf(e)
}

// clientEntryOf is called with the mutex held.
func (r *PortRegistry) clientEntryOf(e *portEntry) types.ClientPort {
	var pid *string
	if e.ProjectID != "" {
		id := e.ProjectID
		pid = &id
	}
	url := ""
	if r.urlFor != nil {
		url = r.urlFor(e.Port)
	}
	return types.ClientPort{Port: e.Port, URL: url, ProjectID: pid}
}

func matchesProject(entryProject, filter string) bool {
	if filter == "" || entryProject == "" {
		return true
	}
	return entryProject == filter
}

func sortPorts(ports []types.ClientPort) {
	for i := 1; i < len(ports); i++ {
		for j := i; j > 0 && ports[j].Port < ports[j-1].Port; j-- {
			ports[j], ports[j-1] = ports[j-1], ports[j]
		}
	}
}

func (r *PortRegistry) notify() {
	// The snapshot is filtered by project, so the bus carries only a
	// signal; subscribers refetch the list they are showing. Live-only: a
	// reconnect refetches on connect, so replaying old signals would just
	// repeat that fetch.
	events.PublishLive(events.EntityPort, "", events.OpUpdated, "")
}
