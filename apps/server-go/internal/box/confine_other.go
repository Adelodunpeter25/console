//go:build !linux && !darwin

package box

import "fmt"

func wrap(_ []string, _ string) ([]string, error) {
	return nil, fmt.Errorf("session boxes need write confinement, unavailable on this platform")
}

func execChild(_ string, _ []string) error {
	return fmt.Errorf("session boxes need write confinement, unavailable on this platform")
}
