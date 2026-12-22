// Egress commands: lend this server's internet, or browse through another one.
package commands

import (
	"fmt"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/egress"
	"github.com/spf13/cobra"
)

// EgressCommand is `console egress`.
func EgressCommand() *cobra.Command {
	root := &cobra.Command{
		Use:   "egress",
		Short: "Send the agent browser's traffic through another of your servers",
		RunE:  func(*cobra.Command, []string) error { return egressStatus() },
	}
	root.AddCommand(&cobra.Command{
		Use:       "share <on|off>",
		Short:     "Let your other servers use this server's internet",
		Args:      cobra.MatchAll(cobra.ExactArgs(1), cobra.OnlyValidArgs),
		ValidArgs: []string{"on", "off"},
		RunE: func(_ *cobra.Command, args []string) error {
			return egressSave(func(s *egress.Settings) { s.Share = args[0] == "on" },
				"Saved. Run 'console restart' so your other servers see it right away.")
		},
	})
	root.AddCommand(&cobra.Command{
		Use:   "via <server name or id|off>",
		Short: "Browse through another server",
		Args:  cobra.ExactArgs(1),
		RunE: func(_ *cobra.Command, args []string) error {
			via := ""
			if args[0] != "off" {
				peer, ok := egress.FindPeer(egress.LoadPeers(daemon.ConsoleDir()), args[0])
				if !ok {
					return fmt.Errorf("no server %q on this account; run 'console egress' to list them", args[0])
				}
				via = peer.ID
			}
			return egressSave(func(s *egress.Settings) { s.Via = via },
				"Saved. Run 'console restart' to apply it to the browser.")
		},
	})
	return root
}

func egressSave(change func(*egress.Settings), done string) error {
	dir := daemon.ConsoleDir()
	s, err := egress.LoadSettings(dir)
	if err != nil {
		return err
	}
	change(&s)
	if err := egress.SaveSettings(dir, s); err != nil {
		return err
	}
	fmt.Println(done)
	return nil
}

func egressStatus() error {
	dir := daemon.ConsoleDir()
	s, err := egress.LoadSettings(dir)
	if err != nil {
		return err
	}
	peers := egress.LoadPeers(dir)
	via := "this server (direct)"
	if p, ok := egress.FindPeer(peers, s.Via); ok {
		via = p.Name
	} else if s.Via != "" {
		via = s.Via + " (not found)"
	}
	fmt.Printf("Browsing through: %s\nSharing this server's internet: %v\n", via, s.Share)
	if len(peers) == 0 {
		fmt.Println("No other servers seen yet. Both need to be signed in ('console login') and running.")
		return nil
	}
	fmt.Println("Other servers:")
	for _, p := range peers {
		note := "not sharing"
		if p.Share {
			note = "sharing"
		}
		fmt.Printf("  %s  %s  %s\n", p.ID, p.Name, note)
	}
	return nil
}
