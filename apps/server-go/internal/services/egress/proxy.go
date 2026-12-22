package egress

import (
	"context"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httputil"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

// unreachableProxy is handed out when the local proxy cannot start, so the
// browser fails instead of going direct.
const unreachableProxy = "http://127.0.0.1:1"

// ProxyURL is the proxy the browser must use, or empty when it goes direct.
func (s *Service) ProxyURL() string {
	settings, err := LoadSettings(s.Dir)
	if err == nil && settings.Via == "" {
		return ""
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.proxy != "" {
		return s.proxy
	}
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		slog.Error("egress: cannot start the local proxy", "error", err)
		return unreachableProxy
	}
	if s.OnListen != nil {
		s.OnListen(ln.Addr().(*net.TCPAddr).Port)
	}
	go func() {
		defer crashreport.Recover()
		_ = http.Serve(ln, s.proxyHandler())
	}()
	s.proxy = "http://" + ln.Addr().String()
	slog.Info("egress: browser traffic goes through another server", "proxy", s.proxy, "via", settings.Via)
	return s.proxy
}

func (s *Service) proxyHandler() http.Handler {
	plain := &httputil.ReverseProxy{
		Rewrite: func(*httputil.ProxyRequest) {},
		Transport: &http.Transport{
			DialContext: func(ctx context.Context, _, addr string) (net.Conn, error) {
				return s.dialVia(ctx, addr)
			},
			// The peer can change between requests.
			DisableKeepAlives: true,
		},
		ErrorHandler: func(w http.ResponseWriter, _ *http.Request, err error) {
			http.Error(w, err.Error(), http.StatusBadGateway)
		},
	}
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodConnect {
			plain.ServeHTTP(w, r)
			return
		}
		upstream, err := s.dialVia(r.Context(), r.Host)
		if err != nil {
			slog.Warn("egress: connect failed", "host", r.Host, "error", err)
			http.Error(w, err.Error(), http.StatusBadGateway)
			return
		}
		client, buf, err := http.NewResponseController(w).Hijack()
		if err != nil {
			_ = upstream.Close()
			return
		}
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
