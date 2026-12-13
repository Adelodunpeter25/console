package utils

import (
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
)

// ShellArgv is the argv that runs a command string in the platform shell.
// This is the one place that decides the shell everywhere (agent bash tool,
// background jobs, project scripts, bench): POSIX sh -c on Unix, and on
// Windows the best available POSIX-like shell — Git Bash or WSL sh when
// present, PowerShell as the always-shipped fallback.
func ShellArgv(command string) []string {
	if runtime.GOOS != "windows" {
		if p, err := exec.LookPath("sh"); err == nil {
			return []string{p, "-c", command}
		}
		return []string{"/bin/sh", "-c", command}
	}
	if p := windowsPOSIXShell(); p != "" {
		return []string{p, "-c", command}
	}
	return []string{"powershell.exe", "-NoProfile", "-NonInteractive", "-Command", command}
}

// DefaultShell is the platform's interactive shell for the terminal: the
// user's SHELL/COMSPEC where set, Git Bash on Windows, PowerShell last.
func DefaultShell() string {
	if runtime.GOOS == "windows" {
		if s := os.Getenv("SHELL"); s != "" {
			return s
		}
		if p, err := exec.LookPath("bash"); err == nil {
			return p
		}
		return "powershell.exe"
	}
	if s := os.Getenv("SHELL"); s != "" {
		return s
	}
	return "/bin/bash"
}

// ShellLabel names the shell ShellArgv runs, for prompts and hints.
func ShellLabel() string {
	if runtime.GOOS != "windows" {
		return "sh"
	}
	if p := windowsPOSIXShell(); p != "" {
		return filepath.Base(p)
	}
	return "PowerShell"
}

// windowsPOSIXShell finds a POSIX shell on Windows: Git Bash first, then
// WSL. Either keeps Unix command syntax (pipes, redirects, $VAR) working,
// which cmd.exe and PowerShell break. The Git install dir is probed
// explicitly because a thin daemon PATH may miss Program Files.
func windowsPOSIXShell() string {
	for _, name := range []string{"bash.exe", "sh.exe"} {
		if p, err := exec.LookPath(name); err == nil {
			return p
		}
	}
	for _, root := range []string{os.Getenv("ProgramFiles"), os.Getenv("ProgramFiles(x86)")} {
		if root == "" {
			continue
		}
		for _, rel := range []string{
			filepath.Join("Git", "bin", "bash.exe"),
			filepath.Join("Git", "usr", "bin", "bash.exe"),
		} {
			p := filepath.Join(root, rel)
			if st, err := os.Stat(p); err == nil && !st.IsDir() {
				return p
			}
		}
	}
	// WSL ships on most Windows 10/11 machines; its sh runs Linux binaries,
	// so only accept it when no native bash exists.
	if p, err := exec.LookPath("wsl.exe"); err == nil {
		return p
	}
	return ""
}

// LooksLikePOSIXShell reports whether argv[0] is a POSIX shell, so callers
// that wrap commands (the read-only sandbox probe) can phrase the probe in
// syntax the shell understands.
func LooksLikePOSIXShell(argv0 string) bool {
	base := strings.ToLower(filepath.Base(argv0))
	return base == "sh" || base == "bash" || base == "sh.exe" || base == "bash.exe" || base == "wsl.exe"
}

func IsWindows() bool { return runtime.GOOS == "windows" }
