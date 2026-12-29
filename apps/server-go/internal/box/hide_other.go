//go:build !linux && !darwin

package box

func hideRule(string, bool) []string { return nil }

func hideArgv(argv, _ []string) ([]string, bool) { return argv, false }
