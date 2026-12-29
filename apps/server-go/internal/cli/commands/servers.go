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
	"github.com/spf13/cobra"
)

// ServersCommand is `console servers`.
func ServersCommand() *cobra.Command {
	root := &cobra.Command{
		Use:   "servers",
		Short: "Let chats on your other servers work on this one",
		RunE:  func(*cobra.Command, []string) error { return serversStatus() },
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
	fmt.Printf("Other servers may work on this one: %v\n", s.Allow)
	fmt.Printf("This needs %s=1 where the server runs, on every server that takes part.\n", remote.EnvFlag)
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
