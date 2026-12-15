// Spike for session boxes: provisions an independent full clone and checks
// that confined commands can write inside it but not outside it. Run with
// `go run ./cmd/boxspike probe <repo>`.
package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/box"

	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

func main() {
	args := os.Args[1:]
	if len(args) > 0 && args[0] == "--box-exec" {
		if len(args) < 3 {
			fmt.Fprintln(os.Stderr, "usage: boxspike --box-exec <root> -- <command...>")
			os.Exit(2)
		}
		childArgv := args[2:]
		if len(childArgv) > 0 && childArgv[0] == "--" {
			childArgv = childArgv[1:]
		}
		if err := box.ExecChild(args[1], childArgv); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}
	if len(args) != 2 || args[0] != "probe" {
		fmt.Fprintln(os.Stderr, "usage: boxspike probe <source-repo>")
		os.Exit(2)
	}
	if err := probe(args[1]); err != nil {
		fmt.Fprintln(os.Stderr, "FAIL:", err)
		os.Exit(1)
	}
}

func probe(repo string) error {
	_, gitEntryErr := os.Lstat(filepath.Join(repo, ".git"))
	isGit := gitEntryErr == nil
	sourceHead := ""
	if isGit {
		var err error
		sourceHead, err = gitsvc.RunGit(repo, "rev-parse", "HEAD")
		if err != nil {
			return err
		}
	}
	info, err := box.Create(repo)
	if err != nil {
		return err
	}
	passed := false
	defer func() {
		if !passed {
			_ = box.Remove(info.Path)
		}
	}()
	fmt.Printf("box: %s (branch %s, source %s)\n", info.Path, info.Branch, info.Repo)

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

	marker := "box-" + filepath.Base(info.Path) + ".txt"
	spikeFile := filepath.Join(info.Path, marker)
	if _, err := confined(info.Path, fmt.Sprintf("printf box > %s", quote(spikeFile))); err != nil {
		return fmt.Errorf("write inside box: %w", err)
	}
	if _, err := os.Stat(filepath.Join(info.Repo, marker)); err == nil {
		return fmt.Errorf("box file %s leaked into source", marker)
	}
	if !isGit {
		fmt.Println("PASS box file writes do not appear in the source folder")
		passed = true
		return nil
	}

	commitCmd := fmt.Sprintf("git -C %s config user.name spike && git -C %s config user.email spike@example.com && git -C %s add %s && git -C %s commit -q -m spike && git -C %s rev-parse HEAD",
		quote(info.Path), quote(info.Path), quote(info.Path), quote(marker), quote(info.Path), quote(info.Path))
	out, err := confined(info.Path, commitCmd)
	if err != nil {
		return fmt.Errorf("commit inside box: %v: %s", err, out)
	}
	boxHead := strings.TrimSpace(out)
	if _, err := gitsvc.RunGit(info.Repo, "cat-file", "-e", boxHead+"^{commit}"); err == nil {
		return fmt.Errorf("box commit %s leaked into source", boxHead)
	}
	sourceAfter, err := gitsvc.RunGit(info.Repo, "rev-parse", "HEAD")
	if err != nil || strings.TrimSpace(sourceHead) != strings.TrimSpace(sourceAfter) {
		return fmt.Errorf("source moved: %s -> %s (%v)", sourceHead, sourceAfter, err)
	}
	fmt.Println("PASS box has its own history; source repo unchanged")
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
