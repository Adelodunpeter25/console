//go:build windows

package tools

// Windows has no sandbox wrapper today (no bwrap/AppContainer equivalent is
// wired), so sandboxArgv keeps its default: plan mode runs commands as
// given, the same fallback the probe documents for a Unix box without one.
