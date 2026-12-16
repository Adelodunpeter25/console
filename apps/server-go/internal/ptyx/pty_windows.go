//go:build windows

package ptyx

import (
	"fmt"
	"os"
	"os/exec"
	"strings"
	"unicode/utf16"
	"unsafe"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"golang.org/x/sys/windows"
)

// ConPTY-backed pseudo-terminal for Windows (Windows 10 1809+). creack/pty
// returns ErrUnsupported there, so the terminal spawns the shell with
// CreateProcess attached to a pseudo-console. Read and write are separate
// pipe ends (unlike a Unix ptmx), so startPTY returns both.

func startPTY(cmd *exec.Cmd, ws *Winsize) (*Term, error) {
	cols, rows := int(ws.Cols), int(ws.Rows)
	if cols <= 0 {
		cols = 80
	}
	if rows <= 0 {
		rows = 24
	}
	var ptyIn, cmdIn, cmdOut, ptyOut windows.Handle
	if err := windows.CreatePipe(&ptyIn, &cmdIn, nil, 0); err != nil {
		return nil, fmt.Errorf("conpty pipe: %w", err)
	}
	if err := windows.CreatePipe(&cmdOut, &ptyOut, nil, 0); err != nil {
		windows.CloseHandle(ptyIn)
		windows.CloseHandle(cmdIn)
		return nil, fmt.Errorf("conpty pipe: %w", err)
	}
	var hpc windows.Handle
	cleanup := func() {
		for _, h := range []windows.Handle{ptyIn, cmdIn, cmdOut, ptyOut} {
			if h != 0 && h != windows.InvalidHandle {
				windows.CloseHandle(h)
			}
		}
		if hpc != 0 {
			windows.ClosePseudoConsole(hpc)
		}
	}
	if err := windows.CreatePseudoConsole(windows.Coord{X: int16(cols), Y: int16(rows)}, ptyIn, ptyOut, 0, &hpc); err != nil {
		cleanup()
		return nil, fmt.Errorf("CreatePseudoConsole: %w", err)
	}
	attrList, err := windows.NewProcThreadAttributeList(1)
	if err != nil {
		cleanup()
		return nil, err
	}
	defer attrList.Delete()
	if err := attrList.Update(windows.PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, unsafe.Pointer(&hpc), unsafe.Sizeof(hpc)); err != nil {
		cleanup()
		return nil, err
	}
	si := &windows.StartupInfoEx{StartupInfo: windows.StartupInfo{Cb: uint32(unsafe.Sizeof(windows.StartupInfoEx{}))}, ProcThreadAttributeList: attrList.List()}
	si.Flags |= windows.STARTF_USESTDHANDLES
	commandLine := quoteCommandLine(append([]string{cmd.Path}, cmd.Args[1:]...))
	cmdLinePtr, err := windows.UTF16PtrFromString(commandLine)
	if err != nil {
		cleanup()
		return nil, err
	}
	var cwdPtr *uint16
	if cmd.Dir != "" {
		if cwdPtr, err = windows.UTF16PtrFromString(cmd.Dir); err != nil {
			cleanup()
			return nil, err
		}
	}
	flags := uint32(windows.EXTENDED_STARTUPINFO_PRESENT | windows.CREATE_UNICODE_ENVIRONMENT)
	var envPtr *uint16
	if cmd.Env != nil {
		envPtr = createEnvBlock(cmd.Env)
	}
	var pi windows.ProcessInformation
	if err := windows.CreateProcess(nil, cmdLinePtr, nil, nil, false, flags, envPtr, cwdPtr, &si.StartupInfo, &pi); err != nil {
		cleanup()
		return nil, fmt.Errorf("conpty process: %w", err)
	}
	// The child owns the console-side ends now; the parent keeps cmdIn to
	// write and cmdOut to read.
	windows.CloseHandle(ptyIn)
	windows.CloseHandle(ptyOut)
	writeEnd := os.NewFile(uintptr(cmdIn), "conpty-in")
	readEnd := os.NewFile(uintptr(cmdOut), "conpty-out")
	cmd.Process = &os.Process{Pid: int(pi.ProcessId)}
	resize := func(c, r int) error {
		return windows.ResizePseudoConsole(hpc, windows.Coord{X: int16(c), Y: int16(r)})
	}
	var killed bool
	kill := func() {
		if killed {
			return
		}
		killed = true
		// Closing the pseudo-console terminates the attached process; the
		// exit watcher below then reports its code. Process/thread handles
		// are closed by that watcher, not here, so it never waits on a
		// closed handle.
		windows.ClosePseudoConsole(hpc)
		_ = writeEnd.Close()
		_ = readEnd.Close()
	}
	exitCh := make(chan int, 1)
	go func() {
		defer crashreport.Recover()
		defer func() {
			windows.CloseHandle(pi.Process)
			windows.CloseHandle(pi.Thread)
		}()
		_, _ = windows.WaitForSingleObject(pi.Process, windows.INFINITE)
		var code uint32
		_ = windows.GetExitCodeProcess(pi.Process, &code)
		exitCh <- int(code)
	}()
	return &Term{Read: readEnd, Write: writeEnd, Pid: int(pi.ProcessId), ExitCode: exitCh, resize: resize, kill: kill}, nil
}

// quoteCommandLine renders argv as a Windows command line: quote an arg
// containing spaces, quotes or tabs, escaping embedded quotes.
func quoteCommandLine(argv []string) string {
	parts := make([]string, 0, len(argv))
	for _, a := range argv {
		if a == "" || strings.ContainsAny(a, " \t\"") {
			a = "\"" + strings.ReplaceAll(a, "\"", "\\\"") + "\""
		}
		parts = append(parts, a)
	}
	return strings.Join(parts, " ")
}

func createEnvBlock(envv []string) *uint16 {
	var u []uint16
	for _, s := range envv {
		u = append(u, utf16.Encode([]rune(s))...)
		u = append(u, 0)
	}
	u = append(u, 0)
	return &u[0]
}
