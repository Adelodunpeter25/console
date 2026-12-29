package utils

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"time"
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

// pathHarvestTimeout bounds each login-shell PATH probe at boot. The
// probes must never hang or fail server startup: every failure path keeps
// the daemon PATH exactly as inherited.
const pathHarvestTimeout = 5 * time.Second

const pathHarvestBegin = "__CONSOLE_PATH_BEGIN__"
const pathHarvestEnd = "__CONSOLE_PATH_END__"

// HarvestLoginPath returns the PATH from the user shell, extracted between
// markers so rc banners on stdout cannot corrupt it. Only PATH is
// harvested, never the full environment: a login shell may export secrets
// the agent must not inherit. The interactive probe (-ic, what a terminal
// runs) wins for ordering; the login probe (-lc) only contributes entries
// the interactive shell lacks (e.g. a PATH set solely in .profile or
// .zprofile), because a login shell can also prepend stale dirs after the
// rc has run. Returns ("", false) when neither probe yields a PATH.
// Best-effort and never fatal. Unix only in v1.
func HarvestLoginPath() (string, bool) {
	if runtime.GOOS == "windows" {
		return "", false
	}
	shell := DefaultShell()
	if shell == "" {
		return "", false
	}
	interactive, iok := probeShellPath(shell, "-ic")
	login, lok := probeShellPath(shell, "-lc")
	if !iok && !lok {
		return "", false
	}
	if !iok {
		return login, true
	}
	if !lok {
		return interactive, true
	}
	return UnionPathFirst(interactive, login), true
}

func probeShellPath(shell, flags string) (string, bool) {
	var script string
	if filepath.Base(shell) == "fish" {
		// fish lists are space-joined; join on the path separator.
		script = "printf '%s\n%s\n%s' '" + pathHarvestBegin + "' (string join ':' $PATH) '" + pathHarvestEnd + "'"
	} else {
		script = "printf '%s\n%s\n%s' '" + pathHarvestBegin + "' \"$PATH\" '" + pathHarvestEnd + "'"
	}
	ctx, cancel := context.WithTimeout(context.Background(), pathHarvestTimeout)
	defer cancel()
	cmd := exec.CommandContext(ctx, shell, flags, script)
	cmd.Stdin = nil
	out, err := cmd.Output()
	if err != nil {
		return "", false
	}
	return extractHarvestedPath(string(out))
}

func extractHarvestedPath(out string) (string, bool) {
	start := strings.Index(out, pathHarvestBegin)
	if start < 0 {
		return "", false
	}
	rest := out[start+len(pathHarvestBegin):]
	end := strings.Index(rest, pathHarvestEnd)
	if end < 0 {
		return "", false
	}
	p := strings.TrimSpace(rest[:end])
	if p == "" {
		return "", false
	}
	// fish space-joins its PATH list; normalize whitespace-separated entries.
	if strings.Contains(p, " ") && !strings.Contains(p, string(os.PathListSeparator)) {
		p = strings.Join(strings.Fields(p), string(os.PathListSeparator))
	}
	return p, true
}

// UnionPathFirst returns first-list entries first (deduped, order kept),
// then any second-list entries not already present. The first list wins
// (interactive PATH: mise/nvm shims first) without dropping tools the
// other PATH forgot.
func UnionPathFirst(first, second string) string {
	seen := map[string]bool{}
	var out []string
	add := func(list string) {
		for _, e := range strings.Split(list, string(os.PathListSeparator)) {
			e = strings.TrimSpace(e)
			if e == "" || seen[e] {
				continue
			}
			seen[e] = true
			out = append(out, e)
		}
	}
	add(first)
	add(second)
	return strings.Join(out, string(os.PathListSeparator))
}

// ResolveLoginPath harvests the shell PATH and unions it ahead of the
// current PATH, installing the result via os.Setenv when changed. It is
// the boot-time fix for a stale daemon PATH (e.g. a daemon launched before
// mise/nvm was activated): every spawn path derives env from os.Environ(),
// so fixing it once here fixes agent bash, background jobs, project
// scripts, and the PTY base env alike, while sh -c stays the executor.
// Best-effort: any harvest failure keeps the inherited PATH. Unix only in
// v1; a no-op on Windows.
func ResolveLoginPath() {
	harvested, ok := HarvestLoginPath()
	if !ok {
		return
	}
	resolved := UnionPathFirst(harvested, os.Getenv("PATH"))
	if resolved != "" && resolved != os.Getenv("PATH") {
		_ = os.Setenv("PATH", resolved)
	}
}
