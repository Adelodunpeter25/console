package terminal

import "github.com/Adelodunpeter25/console/apps/server-go/internal/utils"

// shellArgvFor resolves a command string to argv via the platform shell,
// once, so exec.Command never indexes a twice-resolved slice.
func shellArgvFor(command string) []string { return utils.ShellArgv(command) }
