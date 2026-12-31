//go:build darwin

package terminal

import (
	"bytes"
	"context"
	"encoding/binary"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"time"

	"golang.org/x/sys/unix"
)

const canTellOwner = true

// ownedPorts returns the listening TCP ports of processes that carry mark.
func ownedPorts(mark string) map[int]bool {
	owned := make(map[int]bool)
	if mark == "" {
		return owned
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	out, err := exec.CommandContext(ctx, "lsof", "-nP", "-iTCP", "-sTCP:LISTEN", "-Fpn").Output()
	if err != nil && len(out) == 0 {
		return owned
	}
	checked := make(map[int]bool)
	pid := 0
	for _, line := range strings.Split(string(out), "\n") {
		if line == "" {
			continue
		}
		switch line[0] {
		case 'p':
			pid, _ = strconv.Atoi(line[1:])
		case 'n':
			idx := strings.LastIndex(line, ":")
			port, err := strconv.Atoi(line[idx+1:])
			if idx < 0 || err != nil || pid == 0 || pid == os.Getpid() {
				continue
			}
			ok, seen := checked[pid]
			if !seen {
				ok = carriesMark(pid, mark)
				checked[pid] = ok
			}
			if ok {
				owned[port] = true
			}
		}
	}
	return owned
}

// carriesMark reports whether pid was started, directly or not, by the server
// that mark stands for.
func carriesMark(pid int, mark string) bool {
	for pid > 1 {
		env, ok := processEnv(pid)
		if !ok {
			return false
		}
		for _, entry := range env {
			if value, found := strings.CutPrefix(entry, serverMarkEnv+"="); found {
				return value == mark
			}
		}
		for _, entry := range env {
			if strings.HasPrefix(entry, "PATH=") {
				return false
			}
		}
		// Some servers overwrite their environment; their parent still has one.
		if pid = parentOf(pid); pid == os.Getpid() {
			return true
		}
	}
	return false
}

func parentOf(pid int) int {
	info, err := unix.SysctlKinfoProc("kern.proc.pid", pid)
	if err != nil {
		return 0
	}
	return int(info.Eproc.Ppid)
}

// processEnv reads the environment of a process of this user, from the same
// kernel record ps uses.
func processEnv(pid int) ([]string, bool) {
	raw, err := unix.SysctlRaw("kern.procargs2", pid)
	if err != nil || len(raw) < 4 {
		return nil, false
	}
	argc := int(binary.LittleEndian.Uint32(raw[:4]))
	rest := raw[4:]
	// The executable path, then padding nulls, then argc arguments, then the environment.
	if i := bytes.IndexByte(rest, 0); i >= 0 {
		rest = rest[i:]
	}
	rest = bytes.TrimLeft(rest, "\x00")
	parts := bytes.Split(rest, []byte{0})
	if len(parts) < argc {
		return nil, true
	}
	var env []string
	for _, part := range parts[argc:] {
		if len(part) > 0 {
			env = append(env, string(part))
		}
	}
	return env, true
}
