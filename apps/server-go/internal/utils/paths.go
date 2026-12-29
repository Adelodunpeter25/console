// Storage path resolution. CONSOLE_ENV and CONSOLE_STORAGE_DIR are the only
// inputs.
package utils

import (
	"os"
	"path/filepath"
	"strings"
)

// IgnoredPaths lists directory and file names ignored by tree and search.
//
// Entries are matched exactly against a whole path segment, case-insensitively
// (see IsPathIgnored). Patterns therefore cannot be expressed here — a
// `cmake-build-debug` entry would never match its `cmake-build-release`
// sibling — so only literal segment names belong in this list.
var IgnoredPaths = []string{
	// Version control.
	".git", ".hg", ".svn",

	// JS / TS: dependencies, bundler caches, framework build output.
	"node_modules", "bower_components", ".pnpm-store", ".yarn", ".pnp.cjs",
	"dist", "build", "out", "tmp", ".next", ".nuxt", ".svelte-kit",
	".turbo", ".nx", ".vite", ".vite-temp", ".cache", ".parcel-cache",
	".eslintcache", ".output", ".expo",

	// Native: Cargo target, C/C++ build trees, Android NDK output.
	"target", "bin", "obj", ".cxx", ".externalNativeBuild",

	// Android / Gradle / Kotlin.
	".gradle", ".kotlin",

	// Python: virtualenvs, interpreter caches, coverage output.
	".venv", "venv", "__pycache__", ".pytest_cache", ".mypy_cache",
	".ruff_cache", ".tox", "htmlcov", ".ipynb_checkpoints",

	// IaC, editors, and assistants.
	".terraform", ".idea", ".vscode", ".gemini",

	// OS cruft and coverage reports.
	".ds_store", "thumbs.db", "coverage",
}

// IsPathIgnored reports whether any path segment is an ignored entry.
func IsPathIgnored(path string) bool {
	if path == "" {
		return false
	}
	for _, segment := range strings.Split(path, "/") {
		for _, ignored := range IgnoredPaths {
			if strings.EqualFold(segment, ignored) {
				return true
			}
		}
	}
	return false
}

// IsHiddenName reports whether a client should not show the entry by default.
func IsHiddenName(name string) bool {
	return strings.HasPrefix(name, ".")
}

func ConsoleMode() string {
	switch os.Getenv("CONSOLE_ENV") {
	case "dev":
		return "dev"
	case "production":
		return "production"
	default:
		return "production"
	}
}

func ConsoleStorageDir() string {
	if override := os.Getenv("CONSOLE_STORAGE_DIR"); override != "" {
		return override
	}
	home, _ := os.UserHomeDir()
	folder := ".console"
	if ConsoleMode() == "dev" {
		folder = ".console-dev"
	}
	return filepath.Join(home, folder)
}

func GlobalDBPath() string {
	return filepath.Join(ConsoleStorageDir(), "console-global.db")
}

// GitHubCredentialsPath is the GitHub git-credential file
// (<storage>/github-creds.json, dir 0700 / file 0600). Unlike the
// providers/shared.CredentialPath helpers, which pin ~/.console regardless
// of mode, this resolves through ConsoleStorageDir so dev installs and
// CONSOLE_STORAGE_DIR overrides keep their credentials separate.
// GITHUB_CREDENTIALS_PATH wins outright (tests, unusual deployments).
func GitHubCredentialsPath() string {
	if override := os.Getenv("GITHUB_CREDENTIALS_PATH"); override != "" {
		return override
	}
	return filepath.Join(ConsoleStorageDir(), "github-creds.json")
}

// WorktreesDir is the central root for session worktrees
// ($HOME/console/worktrees/<id>). Centralized here — like ConsoleStorageDir —
// so dev and prod differ: CONSOLE_WORKTREES_DIR wins when set, otherwise
// ~/console-dev in dev mode, ~/console in production.
func WorktreesDir() string {
	if override := os.Getenv("CONSOLE_WORKTREES_DIR"); override != "" {
		return override
	}
	home, _ := os.UserHomeDir()
	folder := "console"
	if ConsoleMode() == "dev" {
		folder = "console-dev"
	}
	return filepath.Join(home, folder, "worktrees")
}

// RemoteWorkspacesDir holds the folders that chats of the account's other
// servers work in ($HOME/console/remote). Commands from those servers are kept
// out of ConsoleStorageDir, so it cannot live there. CONSOLE_REMOTE_DIR wins
// when set.
func RemoteWorkspacesDir() string {
	if override := os.Getenv("CONSOLE_REMOTE_DIR"); override != "" {
		return override
	}
	return filepath.Join(filepath.Dir(WorktreesDir()), "remote")
}

// ProjectsDir is the default root for GitHub clones made without an
// explicit parent folder (the mobile/desktop repo picker).
// CONSOLE_PROJECTS_DIR wins when set, otherwise ~/console-dev/projects in
// dev mode, ~/console/projects in production — the same split WorktreesDir
// uses. Unlike worktrees these are permanent user repos: nothing here is
// ever cleaned up.
func ProjectsDir() string {
	if override := os.Getenv("CONSOLE_PROJECTS_DIR"); override != "" {
		return override
	}
	home, _ := os.UserHomeDir()
	folder := "console"
	if ConsoleMode() == "dev" {
		folder = "console-dev"
	}
	return filepath.Join(home, folder, "projects")
}

// UploadsDir is the root for generic file uploads from the composer
// (<storage>/uploads/<sessionID>/<uploadID>/<name>). Each upload is a 0600
// file in its own 0700 directory; the absolute path rides in the prompt as a
// context file so the agent can read it with its tools. CONSOLE_UPLOADS_DIR
// wins outright (tests, unusual deployments).
func UploadsDir() string {
	if override := os.Getenv("CONSOLE_UPLOADS_DIR"); override != "" {
		return override
	}
	return filepath.Join(ConsoleStorageDir(), "uploads")
}

func UploadsSessionDir(sessionID string) string {
	return filepath.Join(UploadsDir(), sessionID)
}

// PastesDir is the root for large pasted-text attachments
// (<storage>/pastes/<sessionID>/*.log|txt). Each paste is a 0600 file in a
// 0700 per-session directory; the path is handed to the agent as a context
// file and read with read_file/grep on demand. CONSOLE_PASTES_DIR wins
// outright (tests, unusual deployments).
func PastesDir() string {
	if override := os.Getenv("CONSOLE_PASTES_DIR"); override != "" {
		return override
	}
	return filepath.Join(ConsoleStorageDir(), "pastes")
}

func PastesSessionDir(sessionID string) string {
	return filepath.Join(PastesDir(), sessionID)
}

func ProjectStorageDir(storageDir, projectID string) string {
	return filepath.Join(storageDir, "projects", projectID)
}

func ProjectSessionsDir(storageDir, projectID string) string {
	return filepath.Join(ProjectStorageDir(storageDir, projectID), "sessions")
}

func SessionDBPath(storageDir, projectID, sessionID string) string {
	return filepath.Join(ProjectSessionsDir(storageDir, projectID), sessionID+".db")
}

// SessionImagesDir is the folder holding one session's image files, beside its
// database, so it shares the session's lifetime: deleting the session or its
// project deletes the images with no reference counting.
func SessionImagesDir(storageDir, projectID, sessionID string) string {
	if projectID != "" {
		return filepath.Join(ProjectSessionsDir(storageDir, projectID), sessionID+".images")
	}
	return filepath.Join(storageDir, "projects", "scratch", "sessions", sessionID+".images")
}

// ProjectArtifactsDir is the folder holding a project's artifacts: named,
// revisable HTML pages and markdown documents plus their JSON sidecars.
// Artifacts belong to the project, not the session, so they outlive the
// session that made them and deleting a session keeps them.
func ProjectArtifactsDir(storageDir, projectID string) string {
	if projectID == "" {
		projectID = "scratch"
	}
	return filepath.Join(ProjectStorageDir(storageDir, projectID), "artifacts")
}

// SweepLegacySessionRenders deletes pre-artifacts ".renders" folders left by
// the retired render tool. Renders have no legacy support: nothing reads
// those folders, so one startup pass removes the leftovers.
func SweepLegacySessionRenders(storageDir string) {
	matches, _ := filepath.Glob(filepath.Join(storageDir, "projects", "*", "sessions", "*.renders"))
	for _, dir := range matches {
		_ = os.RemoveAll(dir)
	}
}

func ScratchSessionDBPath(storageDir, sessionID string) string {
	return filepath.Join(storageDir, "projects", "scratch", "sessions", sessionID+".db")
}
