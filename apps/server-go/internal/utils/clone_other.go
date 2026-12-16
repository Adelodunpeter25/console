//go:build !linux && !darwin

package utils

import "os"

func cloneFile(_, _ string, _ os.FileMode) (bool, error) { return false, nil }
