// Spike for session boxes: copies a project folder and verifies that confined
// commands can write inside it but not outside it. Run with
// `go run ./cmd/boxspike probe <project-folder>`.
package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

func main() {
	args := os.Args[1:]
	if handled, err := box.HandleExecFlag(args); handled {
		if err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}
	if len(args) != 2 || args[0] != "probe" {
		fmt.Fprintln(os.Stderr, "usage: boxspike probe <project-folder>")
		os.Exit(2)
	}
	if err := probe(args[1]); err != nil {
		fmt.Fprintln(os.Stderr, "FAIL:", err)
		os.Exit(1)
	}
}

func probe(source string) error {
	info, err := box.Create(source)
	if err != nil {
		return err
	}
	passed := false
	defer func() {
		if !passed {
			_ = box.Remove(info.Path)
		}
	}()
	fmt.Printf("box: %s (source %s)\n", info.Path, info.Source)

	if !box.Available(info.Path) {
		return fmt.Errorf("write confinement probe failed for %s", info.Path)
	}
	fmt.Println("PASS confinement backend writes inside, refuses outside")

	outsideDir, err := os.MkdirTemp("", ".box-spike-outside-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(outsideDir)
	outside := filepath.Join(outsideDir, "blocked")
	_, err = confined(info.Path, fmt.Sprintf("printf blocked > %s", quote(outside)))
	if _, statErr := os.Stat(outside); statErr == nil {
		return fmt.Errorf("outside write landed at %s", outside)
	}
	fmt.Printf("PASS outside write refused (%v)\n", err)

	marker := "box-" + info.Name() + ".txt"
	if _, err := confined(info.Path, fmt.Sprintf("printf box > %s", quote(filepath.Join(info.Path, marker)))); err != nil {
		return fmt.Errorf("write inside box: %w", err)
	}
	if _, err := os.Stat(filepath.Join(info.Source, marker)); err == nil {
		return fmt.Errorf("box file %s leaked into source", marker)
	}
	fmt.Println("PASS box file writes do not appear in the source folder")
	passed = true
	return nil
}

func confined(root, command string) (string, error) {
	cmd, err := box.Command(utils.ShellArgv(command), root)
	if err != nil {
		return "", err
	}
	out, err := cmd.CombinedOutput()
	return strings.TrimSpace(string(out)), err
}

func quote(path string) string {
	return "'" + strings.ReplaceAll(path, "'", `'\''`) + "'"
}
