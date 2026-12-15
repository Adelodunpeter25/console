//go:build !linux && !darwin

package box

func cloneFile(_, _ string) (bool, error) { return false, nil }
