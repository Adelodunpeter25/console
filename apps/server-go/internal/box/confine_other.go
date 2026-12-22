//go:build !linux && !darwin

package box

func Supported() bool { return false }

func wrap(_ []string, _ string) ([]string, error) { return nil, ErrUnsupported }

func execChild(_ string, _ []string) error { return ErrUnsupported }
