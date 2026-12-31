package terminal

import (
	"bufio"
	"io"
	"os"
	"strconv"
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

// scanListeningPorts returns every TCP port in LISTEN state, read from the
// kernel tables. ok is false where the table is unavailable; the caller then
// falls back to probing common dev ports. The Linux /proc walk lives here;
// Windows (GetExtendedTcpTable) and macOS (no cheap equivalent) go through
// scanListeningPortsPlatform in port_scan_windows.go / port_scan_other.go.
func scanListeningPorts() (ports []int, ok bool) {
	if ports, ok := scanListeningPortsPlatform(); ok {
		return ports, true
	}
	seen := make(map[int]bool)
	for _, path := range []string{"/proc/net/tcp", "/proc/net/tcp6"} {
		f, err := os.Open(path)
		if err != nil {
			continue
		}
		ok = true
		sc := bufio.NewScanner(f)
		sc.Scan() // header
		for sc.Scan() {
			fields := strings.Fields(sc.Text())
			// fields[1] is local addr:port in hex, fields[3] the socket state (0A = LISTEN).
			if len(fields) < 4 || fields[3] != "0A" {
				continue
			}
			idx := strings.LastIndex(fields[1], ":")
			if idx < 0 {
				continue
			}
			n, err := strconv.ParseUint(fields[1][idx+1:], 16, 16)
			if err != nil || seen[int(n)] {
				continue
			}
			seen[int(n)] = true
			ports = append(ports, int(n))
		}
		f.Close()
	}
	return ports, ok
}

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
