package terminal

import (
	"bufio"
	"io"
	"strings"
	"time"
)

var (
	httpProbeTimeout = time.Second
	nonHTTPRetry     = time.Minute
	maxAutoPerSweep  = 10
)

// maxProbeHead bounds how much of an answer a probe reads.
const maxProbeHead = 16 << 10

// PortLinkHeader marks a port probe, and the answer of a port link to one.
// Another Console server's links look like apps; forwarding them makes links
// of links without end.
const PortLinkHeader = "X-Console-Port-Link"

// speaksHTTP reports whether an app worth forwarding answers on port, so ssh,
// databases, other non-web listeners and port links are never proxied.
func speaksHTTP(port int) bool {
	web, link := probeHTTP(port)
	return web && !link
}

func isPortLink(port int) bool {
	_, link := probeHTTP(port)
	return link
}

func probeHTTP(port int) (web, link bool) {
	conn, err := DialLoopback(port, httpProbeTimeout)
	if err != nil {
		return false, false
	}
	defer conn.Close()
	_ = conn.SetDeadline(time.Now().Add(httpProbeTimeout))
	if _, err := conn.Write([]byte("GET / HTTP/1.0\r\nHost: localhost\r\n" + PortLinkHeader + ": 1\r\n\r\n")); err != nil {
		return false, false
	}
	r := bufio.NewReader(io.LimitReader(conn, maxProbeHead))
	status, _ := r.Peek(5)
	if string(status) != "HTTP/" {
		return false, false
	}
	for {
		line, err := r.ReadString('\n')
		name, _, _ := strings.Cut(line, ":")
		if strings.EqualFold(name, PortLinkHeader) {
			return true, true
		}
		if err != nil || strings.TrimSpace(line) == "" {
			return true, false
		}
	}
}
