//go:build windows

package remote

import (
	"runtime"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"golang.org/x/sys/windows"
)

const (
	esContinuous     = 0x80000000
	esSystemRequired = 0x00000001
)

// stayAwakeNative asks Windows to stay awake. The request belongs to a thread,
// so one thread is held for as long as it lasts.
func stayAwakeNative() func() {
	proc := windows.NewLazySystemDLL("kernel32.dll").NewProc("SetThreadExecutionState")
	stop := make(chan struct{})
	go func() {
		defer crashreport.Recover()
		runtime.LockOSThread()
		defer runtime.UnlockOSThread()
		_, _, _ = proc.Call(uintptr(esContinuous | esSystemRequired))
		<-stop
		_, _, _ = proc.Call(uintptr(esContinuous))
	}()
	return func() { close(stop) }
}
