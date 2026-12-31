package opentunnel

import (
	"context"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/hex"
	"log/slog"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"strconv"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

const portSyncInterval = time.Second

// PortLinks gives every forwarded port its own hostname under the tunnel's, so
// an app is served from "/" on an origin of its own. Each port has a bridge of
// its own: adding or removing one leaves the others connected.
type PortLinks struct {
	Manager *Manager
	// Ports lists the forwarded local ports.
	Ports func() []int
	// Dial connects to a forwarded port.
	Dial func(ctx context.Context, port int) (net.Conn, error)
	// ProbeHeader is sent by a server looking for apps to forward. A link
	// answers with it so that no server forwards the link itself.
	ProbeHeader string
	// Reserve and Release keep the local proxies from being forwarded.
	Reserve, Release func(port int)
	// OnChange runs when a link appears or goes away.
	OnChange func()

	mu    sync.Mutex
	links map[int]*portLink
}

type portLink struct {
	hostname string
	url      string // empty until the bridge is attached
	cancel   context.CancelFunc
}

// URL is the public address of a forwarded port, or "" while it has none.
func (p *PortLinks) URL(port int) string {
	p.mu.Lock()
	defer p.mu.Unlock()
	if l := p.links[port]; l != nil {
		return l.url
	}
	return ""
}

// Run keeps the links matching the forwarded ports until ctx ends.
func (p *PortLinks) Run(ctx context.Context) {
	ticker := time.NewTicker(portSyncInterval)
	defer ticker.Stop()
	for {
		p.sync(ctx)
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
	}
}

func (p *PortLinks) sync(ctx context.Context) {
	id := p.Manager.readyIdentity()
	wanted := map[int]bool{}
	if id != nil {
		for _, port := range p.Ports() {
			wanted[port] = true
		}
	}
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.links == nil {
		p.links = map[int]*portLink{}
	}
	for port, l := range p.links {
		// A replaced tunnel has a new hostname, so its links start over.
		if !wanted[port] || l.hostname != id.Hostname {
			l.cancel()
			delete(p.links, port)
		}
	}
	for port := range wanted {
		if p.links[port] != nil {
			continue
		}
		linkCtx, cancel := context.WithCancel(ctx)
		l := &portLink{hostname: id.Hostname, cancel: cancel}
		p.links[port] = l
		go func() {
			defer crashreport.Recover()
			p.serve(linkCtx, port, id, l)
		}()
	}
}

// routeName is unguessable without the tunnel token and stable across restarts.
func routeName(token string, port int) string {
	mac := hmac.New(sha256.New, []byte(token))
	mac.Write([]byte("port:" + strconv.Itoa(port)))
	return "p-" + hex.EncodeToString(mac.Sum(nil))[:16]
}

func (p *PortLinks) setURL(l *portLink, url string) {
	p.mu.Lock()
	changed := l.url != url
	l.url = url
	p.mu.Unlock()
	if changed && p.OnChange != nil {
		p.OnChange()
	}
}

func (p *PortLinks) serve(ctx context.Context, port int, id *Identity, l *portLink) {
	defer p.setURL(l, "")
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		slog.Warn("opentunnel: cannot serve a port link", "port", port, "error", err)
		return
	}
	local := ln.Addr().(*net.TCPAddr).Port
	p.Reserve(local)
	server := &http.Server{Handler: p.answerProbes(p.proxy(port)), ReadHeaderTimeout: connectTimeout}
	defer func() {
		_ = server.Close()
		p.Release(local)
	}()
	go func() {
		defer crashreport.Recover()
		_ = server.Serve(ln)
	}()

	route := routeName(id.Token, port)
	public := "https://" + route + "." + id.Hostname + "/"
	for attempt := 0; ctx.Err() == nil; {
		attached := time.Time{}
		end := newSession(sessionConfig{
			api: p.Manager.apiURL, id: id.ID, token: id.Token, hostname: id.Hostname,
			route: route, target: ln.Addr().String(),
			cert: p.Manager.certificate, log: p.Manager.log(),
			onAttached: func() {
				attached = time.Now()
				p.setURL(l, public)
			},
		}).run(ctx)
		p.setURL(l, "")
		if end.kind == endShutdown {
			return
		}
		p.Manager.log().Debug("opentunnel: port link disconnected", "port", port, "reason", end.err)
		if !attached.IsZero() && time.Since(attached) >= stableConnection {
			attempt = 0
		}
		if !p.Manager.wait(ctx, &attempt) {
			return
		}
	}
}

func (p *PortLinks) answerProbes(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get(p.ProbeHeader) != "" {
			w.Header().Set(p.ProbeHeader, "1")
			w.WriteHeader(http.StatusNoContent)
			return
		}
		next.ServeHTTP(w, r)
	})
}

// proxy presents the request to the app as a local one: dev servers refuse an
// unknown Host.
func (p *PortLinks) proxy(port int) http.Handler {
	host := "localhost:" + strconv.Itoa(port)
	return &httputil.ReverseProxy{
		Rewrite: func(r *httputil.ProxyRequest) {
			r.SetURL(&url.URL{Scheme: "http", Host: host})
			r.Out.Host = host
			r.Out.Header.Set("X-Forwarded-Host", r.In.Host)
			r.Out.Header.Set("X-Forwarded-Proto", "https")
			// Apps compare a websocket's Origin with their Host. Another site's
			// Origin is left alone, so it is still refused.
			if r.In.Header.Get("Origin") == "https://"+r.In.Host {
				r.Out.Header.Set("Origin", "http://"+host)
			}
		},
		Transport: &http.Transport{
			DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
				return p.Dial(ctx, port)
			},
			// The app's own compression passes through untouched.
			DisableCompression: true,
			IdleConnTimeout:    halfCloseGrace,
		},
		FlushInterval: -1,
		// A redirect to the local address would lead the visitor to their own
		// machine.
		ModifyResponse: func(res *http.Response) error {
			location, err := res.Location()
			if err != nil {
				return nil
			}
			name := location.Hostname()
			if (name == "localhost" || name == "127.0.0.1") && location.Port() == strconv.Itoa(port) {
				location.Scheme, location.Host = "", ""
				res.Header.Set("Location", location.String())
			}
			return nil
		},
		ErrorHandler: func(w http.ResponseWriter, _ *http.Request, _ error) {
			http.Error(w, "the app on this port did not answer", http.StatusBadGateway)
		},
	}
}
