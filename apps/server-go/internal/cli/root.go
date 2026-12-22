// Package cli is the Console Agent management CLI (start, stop, status,
// logs, restart, upgrade, env). It backs the default mode of the multi-call
// console binary; the agent server runs in the same binary under
// CONSOLE_SERVE=1.
package cli

import (
	"fmt"
	"os"
	"time"

	"github.com/spf13/cobra"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/commands"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
)

// Execute runs the CLI. `-h` stays the help flag (Go convention), so host
// is long-only `--host`.
func Execute() {
	root := &cobra.Command{
		Use:   "console",
		Short: "Console Agent - AI coding agent daemon",
		// Reports the commit and build date the binary was linked from, not a
		// hardcoded number: every push to main rebuilds the rolling release,
		// so the commit is the only thing that distinguishes two builds.
		Version: commands.BuildVersion(),
		// Silence cobra's own error printing: Execute reports it once below,
		// so a failing command does not print its message twice.
		SilenceErrors: true,
		SilenceUsage:  true,
	}

	startPort := ""
	startHost := ""
	startDaemon := true
	startNoDaemon := false
	startDev := false
	startPair := false
	startCmd := &cobra.Command{
		Use:   "start",
		Short: "Start the console agent daemon (reuses saved port/host from ~/.console/config.json when flags are omitted)",
		RunE: func(cmd *cobra.Command, args []string) error {
			daemon := startDaemon && !startNoDaemon
			return commands.StartDaemon(commands.StartOptions{
				Port: startPort, Host: startHost, Daemon: daemon, Dev: startDev,
				Pair: startPair,
			})
		},
	}
	startCmd.Flags().StringVarP(&startPort, "port", "p", "", "Port to run the server on (saves to config; omit to reuse saved port)")
	startCmd.Flags().StringVar(&startHost, "host", "", "Host to bind to (saves to config; omit to reuse saved host)")
	startCmd.Flags().BoolVar(&startDaemon, "daemon", true, "Run as background daemon")
	startCmd.Flags().BoolVar(&startNoDaemon, "no-daemon", false, "Run in foreground")
	startCmd.Flags().BoolVar(&startDev, "dev", false, "Use dev storage (~/.console-dev) instead of production (~/.console)")
	startCmd.Flags().BoolVar(&startPair, "pair", false, "Print a pairing code, URL and QR once the daemon is up (mints a grant; 'console pair' does the same on demand)")
	root.AddCommand(startCmd)

	stopQuiet := false
	stopCmd := &cobra.Command{
		Use:   "stop",
		Short: "Stop the running console agent daemon",
		RunE: func(cmd *cobra.Command, args []string) error {
			return commands.StopDaemon(commands.StopOptions{Quiet: stopQuiet})
		},
	}
	stopCmd.Flags().BoolVarP(&stopQuiet, "quiet", "q", false, "Exit status only: no output")
	root.AddCommand(stopCmd)

	statusURL := false
	statusPair := false
	statusQuiet := false
	statusCmd := &cobra.Command{
		Use:   "status",
		Short: "Check the status of the console agent daemon",
		Long: "Report whether the daemon is running, with its pid, uptime and address.\n" +
			"This is a read-only check: it never mints a pairing grant, so it works\n" +
			"regardless of the daemon's write lock. Use --url for a copy-pasteable\n" +
			"pairing URL, or `console pair` for a code and QR.",
		RunE: func(cmd *cobra.Command, args []string) error {
			// A bare status read is a question, not an assertion: "not running"
			// is a valid answer and exits 0, which is what lets
			// `console status || console start` work.
			return commands.StatusDaemon(commands.StatusOptions{URL: statusURL, Pair: statusPair, Quiet: statusQuiet})
		},
	}
	statusCmd.Flags().BoolVar(&statusURL, "url", false, "Print only the pairing URL, one line, for scripts and clipboards (mints a grant)")
	statusCmd.Flags().BoolVar(&statusPair, "pair", false, "Also print a pairing code, URL and QR (mints a grant)")
	statusCmd.Flags().BoolVarP(&statusQuiet, "quiet", "q", false, "Exit status only: no output")
	root.AddCommand(statusCmd)

	// Pairing is a write, so it is opt-in everywhere except here: this is the
	// command that exists to mint a grant, and `status --url` is its quiet
	// sibling for scripts.
	pairDev := false
	pairWaitRemote := 0
	pairURLOnly := false
	pairNoQR := false
	pairJSON := false
	pairCmd := &cobra.Command{
		Use:   "pair",
		Short: "Print a pairing URL to connect a new device to this server",
		Long: "Print a copy-pasteable URL that pairs a device with this server.\n" +
			"The URL carries a one-time grant, so it works once. Paste it into the\n" +
			"Console app on the device you want to connect.\n\n" +
			"--url prints only the URL on one line, for a clipboard or a script.",
		RunE: func(cmd *cobra.Command, args []string) error {
			// The dev flag has to move the storage mode before anything
			// resolves a path, or the grant would be minted against the
			// wrong server.
			if pairDev {
				_ = os.Setenv("CONSOLE_ENV", "dev")
			} else if os.Getenv("CONSOLE_ENV") == "" {
				_ = os.Setenv("CONSOLE_ENV", "production")
			}
			// A server that is still starting creates its tunnel a moment
			// after launch; wait for it so the address is in the output.
			if pairWaitRemote > 0 {
				commands.WaitForRemote(daemon.ConsoleDir(), time.Duration(pairWaitRemote)*time.Second)
			}
			if pairJSON {
				return commands.PrintPairingJSON(daemon.ConsoleDir())
			}
			if pairURLOnly || pairNoQR {
				return commands.PrintPairingURL(daemon.ConsoleDir())
			}
			commands.PrintPairing(daemon.ConsoleDir())
			return nil
		},
	}
	pairCmd.Flags().IntVar(&pairWaitRemote, "wait-remote", 0, "Wait up to this many seconds for the server to create its remote tunnel before printing")
	pairCmd.Flags().BoolVar(&pairJSON, "json", false, "Print the pairing fields as one JSON object, for scripts")
	pairCmd.Flags().BoolVar(&pairURLOnly, "url", false, "Print only the URL, one line, for scripts and clipboards")
	pairCmd.Flags().BoolVar(&pairNoQR, "no-qr", false, "Print the URL instead of the full block with a QR code")
	pairCmd.Flags().BoolVar(&pairDev, "dev", false, "Use dev storage (~/.console-dev) instead of production (~/.console)")
	root.AddCommand(pairCmd)

	logsFollow := false
	logsLines := "50"
	logsRaw := false
	logsTrim := false
	logsCmd := &cobra.Command{
		Use:   "logs",
		Short: "Show console agent daemon logs",
		Long: "Print the daemon log, last lines first. Records are shown humanised\n" +
			"(time, level, message); pass --raw for the exact JSON lines, e.g. to\n" +
			"pipe into jq.",
		RunE: func(cmd *cobra.Command, args []string) error {
			if logsTrim {
				return commands.TrimLogs()
			}
			return commands.LogsDaemon(commands.LogsOptions{Follow: logsFollow, Lines: logsLines, Raw: logsRaw})
		},
	}
	logsCmd.Flags().BoolVarP(&logsFollow, "follow", "f", false, "Follow log output")
	logsCmd.Flags().StringVarP(&logsLines, "lines", "n", "50", "Number of lines to show")
	logsCmd.Flags().BoolVar(&logsRaw, "raw", false, "Print the raw JSON lines instead of the humanised form")
	logsCmd.Flags().BoolVar(&logsTrim, "trim", false, "Roll the daemon log over now instead of printing it")
	root.AddCommand(logsCmd)

	upgradeForce := false
	upgradeCmd := &cobra.Command{
		Use:   "upgrade",
		Short: "Download the latest console binary and restart the daemon",
		Long: "Fetch the newest published build, unless this binary already is it.\n" +
			"The published commit is compared against this build's own, so an\n" +
			"up-to-date install reports that and does nothing.",
		RunE: func(cmd *cobra.Command, args []string) error {
			return commands.UpgradeDaemon(commands.UpgradeOptions{Force: upgradeForce})
		},
	}
	upgradeCmd.Flags().BoolVar(&upgradeForce, "force", false, "Re-download even when this build already matches the published commit")
	root.AddCommand(upgradeCmd)

	var superviseBin, supervisePrev, superviseCommit string
	superviseCmd := &cobra.Command{
		Use:    "auto-restart",
		Short:  "Internal: restart after an auto-update and roll back if the new build fails",
		Hidden: true,
		RunE: func(cmd *cobra.Command, args []string) error {
			return commands.SuperviseRestart(superviseBin, supervisePrev, superviseCommit)
		},
	}
	superviseCmd.Flags().StringVar(&superviseBin, "bin", "", "Installed binary")
	superviseCmd.Flags().StringVar(&supervisePrev, "prev", "", "Previous binary to roll back to")
	superviseCmd.Flags().StringVar(&superviseCommit, "commit", "", "Commit being installed")
	root.AddCommand(superviseCmd)

	restartPort := ""
	restartHost := ""
	restartDev := false
	restartCmd := &cobra.Command{
		Use:   "restart",
		Short: "Restart the console agent daemon (reuses saved port/host when flags are omitted)",
		RunE: func(cmd *cobra.Command, args []string) error {
			return commands.RestartDaemon(commands.RestartOptions{
				Port: restartPort, Host: restartHost, Dev: restartDev,
			})
		},
	}
	restartCmd.Flags().StringVarP(&restartPort, "port", "p", "", "Port to run the server on (omit to reuse saved port)")
	restartCmd.Flags().StringVar(&restartHost, "host", "", "Host to bind to (omit to reuse saved host)")
	restartCmd.Flags().BoolVar(&restartDev, "dev", false, "Use dev storage (~/.console-dev) instead of production (~/.console)")
	root.AddCommand(restartCmd)

	loginEmail, loginCode, loginName, loginAPI := "", "", "", ""
	loginCmd := &cobra.Command{
		Use:   "login",
		Short: "Link this server to your Console account",
		Long: "Ask your Console account to add this server. Without flags you are asked for the\n" +
			"account email and approve the request in the app (Account page). With --code, use a\n" +
			"one-time code created in the app. This is separate from provider logins.",
		RunE: func(cmd *cobra.Command, args []string) error {
			return commands.AccountLogin(commands.LoginOptions{Email: loginEmail, Code: loginCode, Name: loginName, API: loginAPI})
		},
	}
	loginCmd.Flags().StringVar(&loginEmail, "email", "", "Account email (asked for when omitted)")
	loginCmd.Flags().StringVar(&loginCode, "code", "", "One-time code created in the app")
	loginCmd.Flags().StringVar(&loginName, "name", "", "Name for this server (defaults to the hostname)")
	loginCmd.Flags().StringVar(&loginAPI, "api", "", "Control plane address (CONSOLE_CONTROL_PLANE also works)")
	root.AddCommand(loginCmd)
	root.AddCommand(&cobra.Command{
		Use:   "logout",
		Short: "Unlink this server from your Console account",
		RunE:  func(cmd *cobra.Command, args []string) error { return commands.AccountLogout() },
	})

	envCmd := &cobra.Command{
		Use:   "env [KEY=VALUE...]",
		Short: "Show or save the API keys the daemon reads from its environment",
		Long: "With no arguments, prints which known keys are set (values redacted).\n" +
			"With KEY=VALUE pairs, saves them to the env file without prompting.\n" +
			"Run bare (a terminal, no arguments) to be prompted for each key.\n" +
			"Changes apply on the next 'console restart'.",
		RunE: func(cmd *cobra.Command, args []string) error {
			if len(args) > 0 {
				return commands.EnvSet(args)
			}
			// An interactive terminal means the operator wants to be
			// prompted; anything else (a script, a pipe, /dev/null) gets the
			// redacted list instead of a prompt nobody would see.
			if sysproc.IsTerminal(os.Stdin.Fd()) {
				return commands.EnvCommand()
			}
			return commands.EnvList()
		},
	}
	envCmd.AddCommand(&cobra.Command{
		Use:   "list",
		Short: "Print which known keys are set, with values redacted",
		RunE: func(cmd *cobra.Command, args []string) error {
			return commands.EnvList()
		},
	})
	root.AddCommand(envCmd)

	root.AddCommand(commands.ComputerUseCommand())
	root.AddCommand(commands.EgressCommand())

	// Hidden third role of the multi-call binary. git does NOT reach this:
	// it invokes `!CONSOLE_GIT_CREDENTIAL_HELPER=1 <console>` with no
	// subcommand, which cmd/console/main.go dispatches before the serve
	// branch (that ordering is load-bearing — see main.go). This cobra
	// command exists so the helper can be driven by hand for debugging:
	//
	//   printf 'protocol=https\nhost=github.com\n\n' \
	//     | console git-credential-helper get
	//
	// Run (not RunE) plus os.Exit keeps stdout free of anything but the
	// credential protocol.
	root.AddCommand(&cobra.Command{
		Use:    github.HelperSubcommand,
		Short:  "git credential helper (internal)",
		Hidden: true,
		Args:   cobra.MaximumNArgs(1),
		Run: func(cmd *cobra.Command, args []string) {
			op := ""
			if len(args) == 1 {
				op = args[0]
			}
			os.Exit(github.RunCredentialHelper(op, os.Stdin, os.Stdout))
		},
	})

	// One error channel, one exit code. cobra's usage dump is silenced above
	// because a failing command has already said what went wrong; repeating
	// the whole flag list after it is noise.
	if err := root.Execute(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
