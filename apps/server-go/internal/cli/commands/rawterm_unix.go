//go:build !windows

package commands

import (
	"os/exec"
	"strings"
)

// setRawTerminal puts stdin into raw, no-echo mode via stty and returns a
// restore func.
func setRawTerminal() (func(), error) {
	save, err := exec.Command("stty", "-g").Output()
	if err != nil {
		return nil, err
	}
	state := strings.TrimSpace(string(save))
	if err := exec.Command("stty", "-icanon", "-echo", "min", "1").Run(); err != nil {
		return nil, err
	}
	return func() { _ = exec.Command("stty", state).Run() }, nil
}
