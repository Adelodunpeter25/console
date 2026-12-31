//go:build linux

package terminal

import (
	"bufio"
	"bytes"
	"os"
	"strconv"
	"strings"
)

const canTellOwner = true

// ownedPorts returns the listening TCP ports of processes that carry mark.
func ownedPorts(mark string) map[int]bool {
	owned := make(map[int]bool)
	sockets := listeningSockets()
	if mark == "" || len(sockets) == 0 {
		return owned
	}
	for _, name := range dirNames("/proc") {
		// This server can carry its own mark, when it was restarted from one
		// of its terminals, and its ports are not apps.
		pid, err := strconv.Atoi(name)
		if err != nil || pid == os.Getpid() || !carriesMark(pid, mark) {
			continue
		}
		fds := "/proc/" + name + "/fd/"
		for _, fd := range dirNames(fds) {
			link, _ := os.Readlink(fds + fd)
			if port, ok := sockets[link]; ok {
				owned[port] = true
			}
		}
	}
	return owned
}

// listeningSockets maps each TCP socket in LISTEN state to its port, named the
// way /proc/<pid>/fd links to it.
func listeningSockets() map[string]int {
	out := make(map[string]int)
	for _, path := range []string{"/proc/net/tcp", "/proc/net/tcp6"} {
		f, err := os.Open(path)
		if err != nil {
			continue
		}
		sc := bufio.NewScanner(f)
		sc.Scan() // header
		for sc.Scan() {
			fields := strings.Fields(sc.Text())
			// fields[1] is local addr:port in hex, fields[3] the socket state
			// (0A = LISTEN), fields[9] the inode.
			if len(fields) < 10 || fields[3] != "0A" {
				continue
			}
			idx := strings.LastIndex(fields[1], ":")
			if idx < 0 {
				continue
			}
			if port, err := strconv.ParseUint(fields[1][idx+1:], 16, 16); err == nil {
				out["socket:["+fields[9]+"]"] = int(port)
			}
		}
		f.Close()
	}
	return out
}

// carriesMark reports whether pid was started, directly or not, by the server
// that mark stands for.
func carriesMark(pid int, mark string) bool {
	for pid > 1 {
		env, err := os.ReadFile("/proc/" + strconv.Itoa(pid) + "/environ")
		if err != nil {
			return false
		}
		for _, entry := range bytes.Split(env, []byte{0}) {
			if value, ok := bytes.CutPrefix(entry, []byte(serverMarkEnv+"=")); ok {
				return string(value) == mark
			}
		}
		if bytes.Contains(env, []byte("PATH=")) {
			return false
		}
		// Some servers (Puma, nginx) write their process title over their
		// environment. Their parent still has one, or is this server.
		if pid = parentOf(pid); pid == os.Getpid() {
			return true
		}
	}
	return false
}

func parentOf(pid int) int {
	stat, _ := os.ReadFile("/proc/" + strconv.Itoa(pid) + "/stat")
	// The command name, in parentheses, may itself hold spaces and parentheses.
	fields := bytes.Fields(stat[bytes.LastIndexByte(stat, ')')+1:])
	if len(fields) < 2 {
		return 0
	}
	parent, _ := strconv.Atoi(string(fields[1]))
	return parent
}

func dirNames(path string) []string {
	f, err := os.Open(path)
	if err != nil {
		return nil
	}
	defer f.Close()
	names, _ := f.Readdirnames(-1)
	return names
}
