package egress

import (
	"context"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httputil"
	"strconv"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

// unreachableProxy is handed out when the local proxy cannot start although a
// server was chosen, so the browser fails instead of going direct.
const unreachableProxy = "http://127.0.0.1:1"

func agentVia(s Settings) string { return s.Via }
func panelVia(s Settings) string { return s.Panel }

// ProxyURL is the proxy the agent's browser starts with. It is used even when
// the route is direct, so changing the route needs no browser restart.
func (s *Service) ProxyURL() string {
	url, err := s.listen(&s.agent, 0, routeAgent, agentVia)
	if err == nil {
		return url
	}
	slog.Error("egress: cannot start the local proxy", "error", err)
	if settings, err := LoadSettings(s.Dir); err == nil && settings.Via == "" {
		return ""
	}
	return unreachableProxy
}

// PanelProxyURL is the proxy for a desktop browser panel on this machine.
func (s *Service) PanelProxyURL() (string, error) {
	s.applyMu.Lock()
	defer s.applyMu.Unlock()
	settings, err := LoadSettings(s.Dir)
	if err != nil {
		return "", err
	}
	url, err := s.listen(&s.panel, settings.PanelPort, routePanel, panelVia)
	if err != nil {
		return "", err
	}
	_, port, err := net.SplitHostPort(strings.TrimPrefix(url, "http://"))
	if err != nil {
		return "", err
	}
	if n, err := strconv.Atoi(port); err == nil && n != settings.PanelPort {
		settings.PanelPort = n
		return url, SaveSettings(s.Dir, settings)
	}
	return url, nil
}

// Start brings the panel proxy back after a restart when it is in use.
func (s *Service) Start() {
	go func() {
		defer crashreport.Recover()
		s.watch()
	}()
	if settings, err := LoadSettings(s.Dir); err == nil && settings.Panel != "" {
		if _, err := s.PanelProxyURL(); err != nil {
			slog.Error("egress: cannot start the panel proxy", "error", err)
		}
	}
}

func (s *Service) listen(url *string, port int, r route, pick func(Settings) string) (string, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if *url != "" {
		return *url, nil
	}
	ln, err := net.Listen("tcp", net.JoinHostPort("127.0.0.1", strconv.Itoa(port)))
	if err != nil && port != 0 {
		ln, err = net.Listen("tcp", "127.0.0.1:0")
	}
	if err != nil {
		return "", err
	}
	if s.OnListen != nil {
		s.OnListen(ln.Addr().(*net.TCPAddr).Port)
	}
	go func() {
		defer crashreport.Recover()
		_ = http.Serve(ln, s.proxyHandler(r, pick))
	}()
	*url = "http://" + ln.Addr().String()
	return *url, nil
}

func (s *Service) proxyHandler(r route, pick func(Settings) string) http.Handler {
	plain := &httputil.ReverseProxy{
		Rewrite: func(*httputil.ProxyRequest) {},
		Transport: &http.Transport{
			DialContext: func(ctx context.Context, _, addr string) (net.Conn, error) {
				return s.dial(ctx, pick, addr)
			},
			// The route can change between requests.
			DisableKeepAlives: true,
		},
		ErrorHandler: func(w http.ResponseWriter, _ *http.Request, err error) {
			http.Error(w, err.Error(), http.StatusBadGateway)
		},
	}
	return http.HandlerFunc(func(w http.ResponseWriter, req *http.Request) {
		if req.Method != http.MethodConnect {
			plain.ServeHTTP(w, req)
			return
		}
		upstream, err := s.dial(req.Context(), pick, req.Host)
		if err != nil {
			slog.Warn("egress: connect failed", "host", req.Host, "error", err)
			http.Error(w, err.Error(), http.StatusBadGateway)
			return
		}
		client, buf, err := http.NewResponseController(w).Hijack()
		if err != nil {
			_ = upstream.Close()
			return
		}
		// The browser's side is cut: it is local, so closing it cannot block.
		defer s.track(r, client)()
		if _, err := io.WriteString(client, "HTTP/1.1 200 Connection Established\r\n\r\n"); err != nil {
			_ = client.Close()
			_ = upstream.Close()
			return
		}
		// Bytes the client sent along with CONNECT are already buffered.
		if n := buf.Reader.Buffered(); n > 0 {
			early, _ := buf.Reader.Peek(n)
			_, _ = upstream.Write(early)
		}
		pipe(client, upstream)
	})
}
