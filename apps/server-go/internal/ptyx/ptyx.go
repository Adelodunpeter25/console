package ptyx

import (
	"errors"
	"os"
	"os/exec"
)

// Winsize mirrors creack/pty's shape so callers swap imports, not code.
type Winsize struct {
	Rows, Cols, X, Y uint16
}

var ErrUnsupported = errors.New("unsupported")

// Term is a started pseudo-terminal: what to read, write, resize and kill.
// On Unix read and write are the same ptmx file; on Windows (ConPTY) they
// are separate pipe ends, so Term carries both.
type Term struct {
	Read  *os.File
	Write *os.File
	Pid   int
	// ExitCode, when non-nil, delivers the child's exit code once it exits
	// (Windows ConPTY, where the child was not started by os/exec). Nil on
	// Unix, where cmd.Wait reports it.
	ExitCode <-chan int
	resize   func(cols, rows int) error
	kill     func()
}

// Resize updates the terminal window size.
func (t *Term) Resize(cols, rows int) error {
	if t == nil || t.resize == nil {
		return ErrUnsupported
	}
	return t.resize(cols, rows)
}

// Kill terminates the terminal's process.
func (t *Term) Kill() {
	if t != nil && t.kill != nil {
		t.kill()
	}
}

// Close closes both ends; the terminal's process is left as-is.
func (t *Term) Close() {
	if t.Read != nil {
		_ = t.Read.Close()
	}
	if t.Write != nil && t.Write != t.Read {
		_ = t.Write.Close()
	}
}

// StartWithSize starts cmd attached to a pseudo-terminal sized cols x rows.
// cmd must have Path, Args, Dir and Env set (exec.Command does that).
func StartWithSize(cmd *exec.Cmd, ws *Winsize) (*Term, error) {
	return startPTY(cmd, ws)
}

// Setsize is kept for creack/pty parity; prefer Term.Resize.
func Setsize(t *Term, ws *Winsize) error { return t.Resize(int(ws.Cols), int(ws.Rows)) }
