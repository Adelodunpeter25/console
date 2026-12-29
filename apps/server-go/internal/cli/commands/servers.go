// Servers commands: let the account's other servers work on this one.
package commands

import (
	"fmt"
	"os"
	"runtime"
	"slices"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/egress"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
	"github.com/spf13/cobra"
)

// ServersCommand is `console servers`.
func ServersCommand() *cobra.Command {
	root := &cobra.Command{
		Use:   "servers",
		Short: "Let chats on your other servers work on this one",
		RunE:  func(*cobra.Command, []string) error { return serversStatus() },
	}
	for _, on := range []bool{true, false} {
		use, short := "disable", "Turn working with other servers off here, and stop what is running"
		if on {
			use, short = "enable", "Turn working with other servers on here, without a restart"
		}
		root.AddCommand(&cobra.Command{
			Use:   use,
			Short: short,
			Args:  cobra.NoArgs,
			RunE:  func(*cobra.Command, []string) error { return serversEnable(on) },
		})
	}
	root.AddCommand(&cobra.Command{
		Use:       "allow <on|off>",
		Short:     "Let your other servers work here: commands, files, browser, screen, simulators, and this server's GitHub and MCP sign-ins",
		Args:      cobra.MatchAll(cobra.ExactArgs(1), cobra.OnlyValidArgs),
		ValidArgs: []string{"on", "off"},
		RunE: func(_ *cobra.Command, args []string) error {
			done := "Saved. Your other servers can no longer work here, and what they were running is being stopped."
			if args[0] == "on" {
				done = "Saved. Your other servers see it within a few minutes. Chats on them can run commands, change files, use the browser, screen and simulators here, and act with this server's GitHub and MCP sign-ins."
			}
			return serversSave(func(s *remote.Settings) { s.Allow = args[0] == "on" }, done)
		},
	})
	for _, exclude := range []bool{true, false} {
		use, short, done := "include <server name or id>", "Undo exclude", "Saved. It can work here again while access is on."
		if exclude {
			use, short, done = "exclude <server name or id>", "Keep one server out although access is on", "Saved. It can no longer work here."
		}
		root.AddCommand(&cobra.Command{
			Use:   use,
			Short: short,
			Args:  cobra.ExactArgs(1),
			RunE: func(_ *cobra.Command, args []string) error {
				id := args[0]
				if peer, ok := egress.FindPeer(egress.LoadPeers(daemon.ConsoleDir()), id); ok {
					id = peer.ID
				} else if exclude {
					return fmt.Errorf("no server %q on this account; run 'console servers' to list them", id)
				}
				return serversSave(func(s *remote.Settings) {
					s.Exclude = slices.DeleteFunc(s.Exclude, func(x string) bool { return x == id })
					if exclude {
						s.Exclude = append(s.Exclude, id)
					}
				}, done)
			},
		})
	}
	return root
}

// serversEnable saves whether the whole feature is on. The running server reads
// it on every use.
func serversEnable(on bool) error {
	dir := daemon.ConsoleDir()
	if err := utils.SetFeature(dir, remote.Feature, on); err != nil {
		return err
	}
	if !on {
		fmt.Println("Saved. Working with other servers is off here, and what was running is being stopped.")
	} else {
		fmt.Println("Saved. Chats here can work on your other servers that allow it. A chat that already ran code needs codeReset first.")
		if s, err := remote.LoadSettings(dir); err == nil && !s.Allow {
			fmt.Println("Your other servers may not work on this one yet: 'console servers allow on' lets them.")
		}
	}
	fmt.Printf("This is for the server that keeps its data in %s. It takes a few seconds and no restart.\n", dir)
	return nil
}

func serversSave(change func(*remote.Settings), done string) error {
	dir := daemon.ConsoleDir()
	s, err := remote.LoadSettings(dir)
	if err != nil {
		return err
	}
	change(&s)
	if err := remote.SaveSettings(dir, s); err != nil {
		return err
	}
	fmt.Println(done)
	fmt.Printf("This is for the server that keeps its data in %s.\n", dir)
	if on, saved := utils.Feature(dir, remote.Feature); saved && !on {
		fmt.Println("It has no effect while working with other servers is off: 'console servers enable' turns it on.")
	}
	if s.Allow {
		warnUnprotected()
	}
	return nil
}

// warnUnprotected says when commands from other servers can reach the sign-ins
// Console keeps here.
func warnUnprotected() {
	if box.CanHide() && os.Geteuid() != 0 {
		return
	}
	why := "this system has no way to hide them"
	switch {
	case os.Geteuid() == 0:
		why = "Console runs as root here"
	case runtime.GOOS == "linux":
		why = "that needs bubblewrap (bwrap), and a system that lets it create user namespaces"
	}
	fmt.Printf("Warning: commands from your other servers can read Console's own folders here, sign-ins included: %s.\n", why)
}

func serversStatus() error {
	dir := daemon.ConsoleDir()
	s, err := remote.LoadSettings(dir)
	if err != nil {
		return err
	}
	if on, saved := utils.Feature(dir, remote.Feature); !saved {
		fmt.Printf("Working with other servers: on only if the server was started with %s=1. 'console servers enable' or 'disable' decides it from then on.\n", remote.EnvFlag)
	} else if on {
		fmt.Println("Working with other servers: on")
	} else {
		fmt.Println("Working with other servers: off ('console servers enable' turns it on). Nothing below has an effect until then.")
	}
	fmt.Printf("Other servers may work on this one: %v\n", s.Allow)
	if s.Allow {
		warnUnprotected()
	}
	peers := egress.LoadPeers(dir)
	if len(peers) == 0 {
		fmt.Println("No other servers seen yet. Both need to be signed in ('console login') and running.")
		return nil
	}
	fmt.Println("Other servers:")
	for _, p := range peers {
		note := "may work here"
		if slices.Contains(s.Exclude, p.ID) {
			note = "excluded"
		} else if !s.Allow {
			note = "may not work here"
		}
		fmt.Printf("  %s  %s  %s\n", p.ID, p.Name, note)
	}
	return nil
}
