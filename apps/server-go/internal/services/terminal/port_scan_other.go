//go:build !linux && !darwin

package terminal

// Finding the process behind a port has no cheap way here, so only ports that
// a terminal, job or script prints are forwarded.
const canTellOwner = false

func ownedPorts(string) map[int]bool { return nil }
