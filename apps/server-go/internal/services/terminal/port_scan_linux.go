//go:build linux

package terminal

// The /proc walk in port_scan.go covers Linux; nothing platform-specific.
func scanListeningPortsPlatform() ([]int, bool) { return nil, false }
