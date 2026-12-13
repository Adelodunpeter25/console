//go:build windows

package commands

import (
	"os"

	"golang.org/x/sys/windows"
)

// setRawTerminal puts the console into no-echo, raw-input mode so typed
// keys arrive one at a time without echo, mirroring stty -icanon -echo on
// Unix. Returns a restore func.
func setRawTerminal() (func(), error) {
	h := windows.Handle(os.Stdin.Fd())
	var orig uint32
	if err := windows.GetConsoleMode(h, &orig); err != nil {
		return nil, err
	}
	raw := orig &^ uint32(windows.ENABLE_ECHO_INPUT|windows.ENABLE_LINE_INPUT)
	raw |= uint32(windows.ENABLE_PROCESSED_INPUT)
	if err := windows.SetConsoleMode(h, raw); err != nil {
		return nil, err
	}
	return func() { _ = windows.SetConsoleMode(h, orig) }, nil
}
