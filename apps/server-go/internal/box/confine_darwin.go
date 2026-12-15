//go:build darwin

package box

import (
	"fmt"
	"os"
	"os/exec"
	"strings"

	"golang.org/x/sys/unix"
)

func wrap(argv []string, root string) ([]string, error) {
	path, err := exec.LookPath("sandbox-exec")
	if err != nil {
		return nil, fmt.Errorf("box isolation needs sandbox-exec: %w", err)
	}
	escaped := strings.NewReplacer(`\`, `\\`, `"`, `\"`).Replace(root)
	profile := fmt.Sprintf(`(version 1)
(allow default)
(deny file-write*)
(allow file-write* (subpath "%s") (literal "/dev/null") (regex #"^/dev/tty") (regex #"^/dev/fd/"))`, escaped)
	return append([]string{path, "-p", profile}, argv...), nil
}

func execChild(_ string, argv []string) error {
	path, err := exec.LookPath(argv[0])
	if err != nil {
		return err
	}
	return unix.Exec(path, argv, os.Environ())
}
