package main

// Tiny box-exec helper: applies Landlock confinement and execs the real
// command. Deliberately imports only internal/box (plus stdlib via it)
// so re-execing it per boxed command costs ~1ms instead of booting the
// 61MB multi-call console/server binary (~8ms). The server spawns this
// beside itself (console-box-exec next to the console binary, or on PATH
// in dev) and falls back to re-execing itself when it is absent.

import (
	"fmt"
	"os"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/box"
)

func main() {
	if handled, err := box.HandleExecFlag(os.Args[1:]); handled {
		if err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}
	fmt.Fprintln(os.Stderr, "console-box-exec: expected --box-exec <root> -- <command...>")
	os.Exit(2)
}
