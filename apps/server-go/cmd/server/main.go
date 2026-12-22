// Server entry point. Thin wrapper over internal/serve so `go run
// ./cmd/server` stays a server-only dev path; the distributable multi-call
// binary lives in cmd/console.
package main

import (
	"fmt"
	"os"

	boxsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/serve"
)

func main() {
	if handled, err := boxsvc.HandleExecFlag(os.Args[1:]); handled {
		if err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}
	if err := serve.Run(); err != nil {
		os.Exit(1)
	}
}
