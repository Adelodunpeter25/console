// Pairing output for the CLI.
//
// Users link a server with `console login`; pairing is what the test harness
// uses to connect without an account.
//
// The grant is minted directly against the database rather than asked of
// the running server, so `console pair` works before the daemon is up,
// and so no unauthenticated HTTP endpoint has to exist purely to hand out
// credentials.
package commands

import (
	"encoding/json"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/auth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/tunnel"
)

// PairingInfo is everything the operator needs to connect a device.
// json tags keep the machine-readable form stable alongside the human forms.
type PairingInfo struct {
	Host        string `json:"host"`
	Code        string `json:"code"`
	ServerName  string `json:"serverName"`
	ServerID    string `json:"serverId"`
	Remote      string `json:"remote"`
	RemoteReady bool   `json:"remoteReady"`
	NodeID      string `json:"nodeId"`
}

// tunnelDir is where the server keeps its tunnel identity.
func tunnelDir(dir string) string { return filepath.Join(dir, "tunnel") }

// remoteInfo reads the tunnel the server created for itself.
func remoteInfo(dir string) (tunnel.Info, bool) {
	return tunnel.ReadInfo(tunnelDir(dir))
}

// Pairing mints a one-time pairing code and describes how to use it.
func Pairing(dir string) (PairingInfo, error) {
	database, err := db.Open(db.OpenOptions{StorageDir: dir})
	if err != nil {
		return PairingInfo{}, fmt.Errorf("open database: %w", err)
	}
	defer database.Close()

	identity, err := auth.LoadServerIdentityIn(dir)
	if err != nil {
		return PairingInfo{}, err
	}

	// A server that has never been paired gets the first-run grant; one
	// that has gets an operator grant. Both are one-time and unscoped, so
	// either pairs one device — the distinction is in the audit trail, not
	// in what the code can do.
	code := ""
	if paired, err := database.CountAllAuthDevices(); err == nil && paired == 0 {
		code, _, err = auth.CreateGrant(database, auth.PairingKind, "", "", "", auth.PairingTTL())
		if err != nil {
			return PairingInfo{}, fmt.Errorf("create pairing code: %w", err)
		}
	}
	if code == "" {
		code, _, err = auth.CreateGrant(database, auth.OperatorKind, "", "", "", auth.PairingTTL())
		if err != nil {
			return PairingInfo{}, fmt.Errorf("create pairing code: %w", err)
		}
	}

	base := publicBaseURL(dir)
	info := PairingInfo{
		Host:       hostPort(base),
		Code:       code,
		ServerName: identity.Name,
		ServerID:   identity.ID,
	}
	// A device off the local network can only use the tunnel.
	if remote, ok := remoteInfo(dir); ok && strings.TrimSpace(os.Getenv("CONSOLE_PUBLIC_URL")) == "" {
		info.Remote, info.RemoteReady = remote.URL, remote.Ready
		info.NodeID = remote.NodeID
		if remote.NodeID != "" {
			info.Remote = auth.IrohBaseURL(remote.NodeID)
		}
	}
	return info, nil
}

// PrintPairingJSON writes the pairing fields as one JSON object. Unlike the
// human form it prints no prose, so a caller can parse it.
func PrintPairingJSON(dir string) error {
	info, err := Pairing(dir)
	if err != nil {
		return err
	}
	return json.NewEncoder(os.Stdout).Encode(info)
}

// PrintPairing writes the host, remote address and one-time code.
func PrintPairing(dir string) {
	info, err := Pairing(dir)
	if err != nil {
		fmt.Fprintf(os.Stderr, "Could not create a pairing code: %v\n", err)
		return
	}
	fmt.Printf("One-time pairing code:\n\n")
	fmt.Printf("  Host: %s\n", info.Host)
	if info.Remote != "" {
		note := ""
		if !info.RemoteReady {
			note = "  (getting its certificate; usable in a minute)"
		}
		fmt.Printf("  Remote url : %s%s\n", info.Remote, note)
	}
	fmt.Printf("  Code: %s\n", info.Code)
}

// printLoginHint tells an operator how to link this server, unless it is
// already linked.
func printLoginHint(dir string) {
	if _, err := cloudauth.LoadCredential(dir); err != nil {
		fmt.Println("Run 'console login' to link this server to your Console account")
	}
}

// publicBaseURL is the address a client should use to reach this server.
//
// CONSOLE_PUBLIC_URL wins outright: a server behind a tunnel, reverse proxy
// or load balancer is not reachable at the address it binds, so the operator
// states the address clients should use instead. It carries its own scheme,
// so an https endpoint stays https.
//
// The environment wins over the saved config, because that is the order the
// server itself resolves its listen address in: a server started with
// PORT=3999 listens on 3999, whatever the saved config says, and a URL
// pointing somewhere else would simply not connect.
//
// The configured host is often 0.0.0.0 — a bind address, not a dialable
// one. A wildcard is replaced with the machine's dialable address so the URL
// works from a phone, and with loopback when there is no LAN at all.
func publicBaseURL(dir string) string {
	if override := strings.TrimSpace(os.Getenv("CONSOLE_PUBLIC_URL")); override != "" {
		return strings.TrimRight(override, "/")
	}
	cfg := daemon.LoadConfig(dir)
	host := strings.TrimSpace(os.Getenv("HOST"))
	if host == "" {
		host = strings.TrimSpace(cfg.Host)
	}
	if host == "" || host == "0.0.0.0" || host == "::" {
		host = lanAddress()
	}
	port := strings.TrimSpace(os.Getenv("PORT"))
	if port == "" {
		port = strings.TrimSpace(cfg.Port)
	}
	if port == "" {
		port = "3000"
	}
	return fmt.Sprintf("http://%s:%s", host, port)
}

// hostPort renders a base URL as "host:port" — the form a client's host
// field takes, and the shorter of the two to read.
//
// The scheme is dropped only when it is the default one. A client's host
// field assumes http when it carries no scheme, so an https address has to
// keep its own or it would be spoken to in the wrong protocol.
func hostPort(baseURL string) string {
	trimmed := strings.TrimSuffix(strings.TrimSpace(baseURL), "/")
	return strings.TrimPrefix(trimmed, "http://")
}

// lanAddress finds the address a client should use to reach this machine.
//
// The default route's source address wins: it is the address the kernel
// itself picks for outbound traffic, so it is the one the outside world can
// reach. A cloud host usually carries several routable addresses at once —
// docker0, a VPC NIC, a public NIC — and the first one the interface list
// happens to yield is frequently the wrong one.
//
// Loopback is the fallback when the machine has no external interface.
func lanAddress() string {
	return SelectDialableAddress(defaultRouteIP(), interfaceAddresses())
}

// defaultRouteIP asks the kernel which source address it would use for an
// outbound connection.
//
// A UDP "connect" is a local route lookup — it sends no packets — so this
// costs no network traffic and needs no external service. It fails only when
// the machine has no default route at all, such as an isolated container.
func defaultRouteIP() net.IP {
	conn, err := net.Dial("udp", "8.8.8.8:80")
	if err != nil {
		return nil
	}
	defer conn.Close()
	addr, ok := conn.LocalAddr().(*net.UDPAddr)
	if !ok || addr.IP == nil {
		return nil
	}
	ip := addr.IP
	if ip.IsLoopback() || ip.IsUnspecified() {
		return nil
	}
	if v4 := ip.To4(); v4 != nil {
		return v4
	}
	return nil
}

// interfaceAddresses lists the routable IPv4 addresses on the machine's
// interfaces, in the order the OS reports them.
func interfaceAddresses() []net.IP {
	ifaces, err := net.Interfaces()
	if err != nil {
		return nil
	}
	var out []net.IP
	for _, iface := range ifaces {
		if iface.Flags&net.FlagUp == 0 || iface.Flags&net.FlagLoopback != 0 {
			continue
		}
		addrs, err := iface.Addrs()
		if err != nil {
			continue
		}
		for _, addr := range addrs {
			ipNet, ok := addr.(*net.IPNet)
			if !ok {
				continue
			}
			if ip := ipNet.IP.To4(); ip != nil && !ip.IsLoopback() {
				out = append(out, ip)
			}
		}
	}
	return out
}

// SelectDialableAddress picks the address a client should use to reach a
// machine.
//
// routeIP is the source address the kernel would use for outbound traffic,
// and is nil when the machine has no default route. interfaceIPs are the
// routable addresses found on the machine's interfaces.
//
// The default route's address is preferred because it is the one the outside
// world can reach; the interface addresses are only a fallback for a machine
// with no default route, where the first routable address is the best guess
// available.
func SelectDialableAddress(routeIP net.IP, interfaceIPs []net.IP) string {
	if routeIP != nil {
		if v4 := routeIP.To4(); v4 != nil && !v4.IsLoopback() && !v4.IsUnspecified() {
			return v4.String()
		}
	}
	for _, ip := range interfaceIPs {
		if v4 := ip.To4(); v4 != nil && !v4.IsLoopback() && !v4.IsUnspecified() {
			return v4.String()
		}
	}
	return "127.0.0.1"
}
