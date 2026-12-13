//go:build !windows

package ptyx

import (
	"os/exec"

	"github.com/creack/pty"
)

func startPTY(cmd *exec.Cmd, ws *Winsize) (*Term, error) {
	ptmx, err := pty.StartWithSize(cmd, &pty.Winsize{Cols: ws.Cols, Rows: ws.Rows})
	if err != nil {
		return nil, err
	}
	pid := 0
	if cmd.Process != nil {
		pid = cmd.Process.Pid
	}
	return &Term{
		Read: ptmx, Write: ptmx, Pid: pid,
		resize: func(cols, rows int) error {
			return pty.Setsize(ptmx, &pty.Winsize{Cols: uint16(cols), Rows: uint16(rows)})
		},
		kill: func() {
			_ = ptmx.Close()
			if cmd.Process != nil {
				_ = cmd.Process.Kill()
			}
		},
	}, nil
}
