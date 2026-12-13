package projects

import "github.com/Adelodunpeter25/console/apps/server-go/internal/utils"

// shellArgvFor resolves a script command to argv via the platform shell.
func shellArgvFor(command string) []string { return utils.ShellArgv(command) }
