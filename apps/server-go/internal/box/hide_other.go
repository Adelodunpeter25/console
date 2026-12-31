//go:build !linux && !darwin

package box

func hideRule(string, bool) []string { return nil }
