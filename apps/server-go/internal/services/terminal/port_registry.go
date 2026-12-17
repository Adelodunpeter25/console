// Localhost port discovery + reverse proxy: observe terminal
// and job output for localhost URLs, probe liveness, allocate a proxy port
// per entry (HTTP + WebSocket passthrough), reap dead entries.
package terminal

import (
	"context"
	"fmt"
	"github.com/MoeForge/moego/regexp"
	"log/slog"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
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
	defaultProxyStart = 45000
	defaultProxyEnd   = 45999
	probeTimeout      = 2 * time.Second
	// A candidate (host:port) is well under this, so the carried partial line
	// only needs its last bytes. Without a cap, output with no newline (a
	// \r progress bar) grows the tail and rescans it on every read.
	maxLineTailBytes = 512
)

var (
	candidatePattern = regexp.MustCompile(`(?i)(?:https?://)?(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1\]|\d{1,3}(?:\.\d{1,3}){3})(?::|\s*:\s*)(\d{1,5})`)
	osc8Pattern      = regexp.MustCompile("\x1b]8;[^\x1b\x07]*?(?:\x07|\x1b\\\\)([\\s\\S]*?)\x1b]8;[^\x1b\x07]*?(?:\x07|\x1b\\\\)")
	oscPattern       = regexp.MustCompile("\x1b][^\x07]*(?:\x07|\x1b\\\\)")
	csiPattern       = regexp.MustCompile("\x1b\\[[0-?]*[ -/]*[@-~]")

	defaultCandidatePorts = []int{
		3000, 3001, 3002, 3003, 3004, 3005, 3008,
		4000, 4001, 4173, 4200, 4321,
		5000, 5001, 5173, 5174, 5175,
		8000, 8001, 8080, 8081, 8088, 8888,
		9000, 9001, 9090, 10000,
	}
)

type PortOwner struct {
	Kind string // terminal | job
	ID   string
}

type portEntry struct {
	Port      int
	ProxyPort int
	Owner     *PortOwner
	Manual    bool
	ProjectID string
	proxy     *http.Server
}

type PortRegistry struct {
	mu         sync.Mutex
	entries    map[int]*portEntry
	probing    map[int]bool
	ownerBuf   map[string]string
	ownerEpoch map[string]int
	proxyStart int
	proxyEnd   int
	nextProxy  int
	reaping    bool
	closed     bool
	reserved   map[int]bool
	nonHTTP    map[int]time.Time
}

func NewPortRegistry() *PortRegistry {
	return &PortRegistry{
		entries:    make(map[int]*portEntry),
		probing:    make(map[int]bool),
		ownerBuf:   make(map[string]string),
		ownerEpoch: make(map[string]int),
		reserved:   make(map[int]bool),
		nonHTTP:    make(map[int]time.Time),
		proxyStart: rangeFromEnv("PROXY_PORT_START", defaultProxyStart),
		proxyEnd:   rangeFromEnv("PROXY_PORT_END", defaultProxyEnd),
		nextProxy:  rangeFromEnv("PROXY_PORT_START", defaultProxyStart),
	}
}

func rangeFromEnv(name string, fallback int) int {
	v, err := strconv.Atoi(os.Getenv(name))
	if err == nil && v >= 1024 && v <= 65535 {
		return v
	}
	return fallback
}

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
			if isListening(port) {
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
		return r.clientEntry(existing, "localhost"), nil
	}
	entry, err := r.createEntry(port, nil, true, projectID)
	if err != nil {
		return types.ClientPort{}, err
	}
	return r.clientEntry(entry, "localhost"), nil
}

func (r *PortRegistry) createEntry(port int, owner *PortOwner, manual bool, projectID string) (*portEntry, error) {
	total := r.proxyEnd - r.proxyStart + 1
	if total <= 0 {
		return nil, fmt.Errorf("No free proxy ports in range %d-%d.", r.proxyStart, r.proxyEnd)
	}

	r.mu.Lock()
	start := r.nextProxy
	r.mu.Unlock()

	var ln net.Listener
	proxyPort := 0
	for i := 0; i < total; i++ {
		p := r.proxyStart + ((start - r.proxyStart + i) % total)
		r.mu.Lock()
		if r.closed {
			r.mu.Unlock()
			return nil, fmt.Errorf("registry closed")
		}
		if existing := r.entries[port]; existing != nil {
			r.mu.Unlock()
			return existing, nil
		}
		_, taken := r.entriesByProxy(p)
		r.mu.Unlock()
		if taken {
			continue
		}
		l, err := net.Listen("tcp", fmt.Sprintf("0.0.0.0:%d", p))
		if err != nil {
			continue
		}
		ln = l
		proxyPort = p
		break
	}
	if ln == nil {
		return nil, fmt.Errorf("No free proxy ports in range %d-%d.", r.proxyStart, r.proxyEnd)
	}

	target, _ := url.Parse(fmt.Sprintf("http://127.0.0.1:%d", port))
	proxy := &httputil.ReverseProxy{
		Rewrite: func(pr *httputil.ProxyRequest) {
			pr.SetURL(target)
			pr.Out.Host = pr.In.Host
		},
		Transport: &http.Transport{
			DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
				return DialLoopbackContext(ctx, port)
			},
		},
	}
	server := &http.Server{
		Addr:              fmt.Sprintf("0.0.0.0:%d", proxyPort),
		Handler:           proxy, // ReverseProxy passes WebSocket upgrades through
		ReadHeaderTimeout: 10 * time.Second,
	}
	entry := &portEntry{
		Port: port, ProxyPort: proxyPort, Owner: owner, Manual: manual, ProjectID: projectID, proxy: server,
	}

	r.mu.Lock()
	if r.closed {
		r.mu.Unlock()
		_ = ln.Close()
		return nil, fmt.Errorf("registry closed")
	}
	if existing := r.entries[port]; existing != nil {
		r.mu.Unlock()
		_ = ln.Close()
		return existing, nil
	}
	r.nextProxy = r.proxyStart + ((proxyPort - r.proxyStart + 1) % total)
	r.entries[port] = entry
	r.mu.Unlock()

	go func() {
		defer crashreport.Recover()
		if err := server.Serve(ln); err != nil && err != http.ErrServerClosed {
			slog.Warn("port proxy stopped", "port", port, "proxy", proxyPort, "error", err)
		}
	}()

	r.notify()
	return entry, nil
}

// entriesByProxy is called with the mutex held.
func (r *PortRegistry) entriesByProxy(proxyPort int) (*portEntry, bool) {
	for _, e := range r.entries {
		if e.ProxyPort == proxyPort {
			return e, true
		}
	}
	return nil, false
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
func (r *PortRegistry) List(host, projectID string) []types.ClientPort {
	r.mu.Lock()
	entries := make([]*portEntry, 0, len(r.entries))
	for _, e := range r.entries {
		entries = append(entries, e)
	}
	r.mu.Unlock()
	for _, e := range entries {
		if !isListening(e.Port) {
			r.Remove(e.Port, "")
		}
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	out := make([]types.ClientPort, 0)
	for _, e := range r.entries {
		if matchesProject(e.ProjectID, projectID) {
			out = append(out, clientEntryOf(e, host))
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
	if entry.proxy != nil {
		ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		defer cancel()
		_ = entry.proxy.Shutdown(ctx)
	}
	r.notify()
	return true
}

// Unforward tears down a forwarded port tunnel/proxy for the given project.
func (r *PortRegistry) Unforward(port int, projectID string) bool {
	return r.Remove(port, projectID)
}

// Reserve keeps a port (the API's own) out of auto-detection.
func (r *PortRegistry) Reserve(port int) {
	r.mu.Lock()
	r.reserved[port] = true
	r.mu.Unlock()
}

// DetectListening returns listening ports worth forwarding: any port in
// 1024-65535 that is not ours, not a proxy port and not already tracked.
// Without /proc it falls back to probing common dev ports.
func (r *PortRegistry) DetectListening() []int {
	ports, ok := scanListeningPorts()
	if !ok {
		ports = nil
		for _, p := range defaultCandidatePorts {
			if isListening(p) {
				ports = append(ports, p)
			}
		}
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	out := make([]int, 0, len(ports))
	for _, p := range ports {
		if p < 1024 || r.reserved[p] || (p >= r.proxyStart && p <= r.proxyEnd) {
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

// autoForward registers newly listening HTTP servers regardless of how they
// were started, so a nohup/systemd/docker server needs no terminal output.
func (r *PortRegistry) autoForward() {
	count := 0
	for _, p := range r.DetectListening() {
		if count >= maxAutoPerSweep {
			return
		}
		if !speaksHTTP(p) {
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
	// Probe concurrently so one slow port (filtered connection, 2s dial
	// timeout) can't stretch the whole sweep — sequential probing let
	// removals lag far behind the reaper interval.
	var wg sync.WaitGroup
	for _, p := range ports {
		wg.Add(1)
		go func(port int) {
			defer wg.Done()
			if !isListening(port) {
				r.Remove(port, "")
			}
		}(p)
	}
	wg.Wait()
	r.mu.Lock()
	r.reaping = false
	r.mu.Unlock()
}

func (r *PortRegistry) clientEntry(e *portEntry, host string) types.ClientPort {
	r.mu.Lock()
	defer r.mu.Unlock()
	return clientEntryOf(e, host)
}

func clientEntryOf(e *portEntry, host string) types.ClientPort {
	var pid *string
	if e.ProjectID != "" {
		id := e.ProjectID
		pid = &id
	}
	host = strings.TrimSuffix(host, regexp.MustCompile(`:\d+$`).FindString(host))
	return types.ClientPort{Port: e.Port, URL: fmt.Sprintf("http://%s:%d", host, e.ProxyPort), ProjectID: pid}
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
	// The snapshot is filtered by host and project, so the bus carries only a
	// signal; subscribers refetch the list they are showing. Live-only: a
	// reconnect refetches on connect, so replaying old signals would just
	// repeat that fetch.
	events.PublishLive(events.EntityPort, "", events.OpUpdated, "")
}
