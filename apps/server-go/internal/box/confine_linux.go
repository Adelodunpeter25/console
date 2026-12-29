//go:build linux

package box

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"sync"
	"unsafe"

	"golang.org/x/sys/unix"
)

// boxExecHelperName is the tiny standalone Landlock helper binary
// (cmd/boxexec) installed beside the console binary. Re-execing it per
// boxed command costs about 1ms; re-execing the multi-call console or
// server binary costs about 8ms of Go runtime startup before Landlock
// is even applied. Resolution order: explicit CONSOLE_BOX_EXEC env,
// sibling of the running executable, then PATH. Any miss falls back to
// re-execing the running executable, which keeps working in dev
// (go run and make dev-server) where no sibling exists.
const boxExecHelperName = "console-box-exec"

var (
	boxHelperOnce sync.Once
	boxHelperPath string
)

func boxExecHelper() string {
	boxHelperOnce.Do(func() {
		if p := os.Getenv("CONSOLE_BOX_EXEC"); p != "" {
			if _, err := os.Stat(p); err == nil {
				boxHelperPath = p
				return
			}
		}
		if exe, err := os.Executable(); err == nil {
			candidate := filepath.Join(filepath.Dir(exe), boxExecHelperName)
			if _, err := os.Stat(candidate); err == nil {
				boxHelperPath = candidate
				return
			}
		}
		if p, err := exec.LookPath(boxExecHelperName); err == nil {
			boxHelperPath = p
		}
	})
	return boxHelperPath
}

func Supported() bool { return landlockVersion() > 0 }

func wrap(argv []string, root string) ([]string, error) {
	if !Supported() {
		return nil, ErrUnsupported
	}
	exe := boxExecHelper()
	if exe == "" {
		var err error
		exe, err = os.Executable()
		if err != nil {
			return nil, err
		}
	}
	return append([]string{exe, "--box-exec", root, "--"}, argv...), nil
}

// execChild applies a Landlock write policy to this thread and replaces the
// process with the command. Landlock forbids every write except under root;
// reading and networking are untouched. It needs no root or bwrap, but it
// does need a kernel with Landlock enabled.
func execChild(root string, argv []string) error {
	access := uint64(unix.LANDLOCK_ACCESS_FS_WRITE_FILE |
		unix.LANDLOCK_ACCESS_FS_MAKE_REG |
		unix.LANDLOCK_ACCESS_FS_MAKE_DIR |
		unix.LANDLOCK_ACCESS_FS_MAKE_SYM |
		unix.LANDLOCK_ACCESS_FS_MAKE_FIFO |
		unix.LANDLOCK_ACCESS_FS_MAKE_SOCK |
		unix.LANDLOCK_ACCESS_FS_MAKE_CHAR |
		unix.LANDLOCK_ACCESS_FS_REMOVE_FILE |
		unix.LANDLOCK_ACCESS_FS_REMOVE_DIR)
	// ABI v2 added REFER, the right to link or rename a file into a
	// different directory than its source. Without it the kernel answers
	// such links with EXDEV ("Invalid cross-device link") even when both
	// directories sit inside the box, which breaks cargo's hardlink-heavy
	// builds. Grant it on the box rule below as well.
	if landlockVersion() >= 2 {
		access |= unix.LANDLOCK_ACCESS_FS_REFER
	}
	if landlockVersion() >= 3 {
		access |= unix.LANDLOCK_ACCESS_FS_TRUNCATE
	}

	ruleset, _, errno := unix.Syscall(unix.SYS_LANDLOCK_CREATE_RULESET,
		uintptr(unsafe.Pointer(&unix.LandlockRulesetAttr{Handled_access_fs: access})),
		uintptr(unsafe.Sizeof(unix.LandlockRulesetAttr{})), 0)
	if errno != 0 {
		return fmt.Errorf("landlock ruleset: %w", errno)
	}
	if err := allowWrites(ruleset, root, access); err != nil {
		return err
	}
	// git and shells open /dev/null read-write even for harmless operations.
	devAccess := uint64(unix.LANDLOCK_ACCESS_FS_WRITE_FILE)
	if landlockVersion() >= 3 {
		devAccess |= unix.LANDLOCK_ACCESS_FS_TRUNCATE
	}
	if err := allowWrites(ruleset, "/dev/null", devAccess); err != nil {
		return err
	}

	runtime.LockOSThread()
	if err := unix.Prctl(unix.PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0); err != nil {
		return fmt.Errorf("landlock no_new_privs: %w", err)
	}
	_, _, errno = unix.Syscall(unix.SYS_LANDLOCK_RESTRICT_SELF, ruleset, 0, 0)
	if errno != 0 {
		return fmt.Errorf("landlock restrict: %w", errno)
	}
	path, err := exec.LookPath(argv[0])
	if err != nil {
		return err
	}
	return unix.Exec(path, argv, os.Environ())
}

func allowWrites(ruleset uintptr, path string, access uint64) error {
	dir, err := unix.Open(path, unix.O_PATH|unix.O_CLOEXEC, 0)
	if err != nil {
		return fmt.Errorf("open %s for landlock: %w", path, err)
	}
	rule := unix.LandlockPathBeneathAttr{Allowed_access: access, Parent_fd: int32(dir)}
	_, _, errno := unix.Syscall6(unix.SYS_LANDLOCK_ADD_RULE, ruleset,
		uintptr(unix.LANDLOCK_RULE_PATH_BENEATH), uintptr(unsafe.Pointer(&rule)), 0, 0, 0)
	if errno != 0 {
		return fmt.Errorf("landlock allow %s: %w", path, errno)
	}
	return nil
}

func landlockVersion() int {
	version, _, errno := unix.Syscall(unix.SYS_LANDLOCK_CREATE_RULESET, 0, 0, unix.LANDLOCK_CREATE_RULESET_VERSION)
	if errno != 0 {
		return 0
	}
	return int(version)
}
