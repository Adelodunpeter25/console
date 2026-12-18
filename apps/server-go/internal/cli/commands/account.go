// Account commands: link this server to a Console account.
package commands

import (
	"bufio"
	"context"
	"fmt"
	"os"
	"os/signal"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
)

// LoginOptions selects how this server joins an account.
type LoginOptions struct {
	Email string
	Code  string
	Name  string
	API   string
}

// AccountLogin links this server to a Console account, either by a one-time
// code from an app or by asking the account's owner to approve it.
func AccountLogin(opts LoginOptions) error {
	dir := daemon.ConsoleDir()
	if cred, err := cloudauth.LoadCredential(dir); err == nil {
		return fmt.Errorf("already signed in to a Console account (server %s); run 'console logout' first", cred.ServerID)
	}
	api := cloudauth.ResolveAPI(opts.API, cloudauth.DefaultAPI)
	machine := cloudauth.DefaultMachine(opts.Name)
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt)
	defer stop()

	if strings.TrimSpace(opts.Code) != "" {
		cred, err := cloudauth.EnrollWithCode(ctx, dir, api, opts.Code, machine)
		if err != nil {
			return err
		}
		fmt.Printf("Signed in as %s (server %s). Restart the daemon if it is running: console restart\n", orDash(cred.Account), cred.ServerID)
		return nil
	}

	email := strings.TrimSpace(opts.Email)
	if email == "" {
		fmt.Print("Account email: ")
		line, _ := bufio.NewReader(os.Stdin).ReadString('\n')
		email = strings.TrimSpace(line)
	}
	if email == "" {
		return fmt.Errorf("an email address is required")
	}
	req, err := cloudauth.RequestEnrollment(ctx, api, email, machine)
	if err != nil {
		return err
	}
	fmt.Printf("Request sent. Open Console on another device, go to Account, and approve this machine.\n")
	fmt.Printf("Confirm code: %s (it must match what the app shows)\n", req.CheckCode)
	fmt.Printf("Waiting for approval (expires %s)...\n", req.ExpiresAt.Format("15:04"))
	cred, err := req.Wait(ctx, dir, api, 2*time.Second)
	if err != nil {
		return err
	}
	fmt.Printf("Approved. This server is now %s on your account. Restart the daemon if it is running: console restart\n", cred.ServerID)
	return nil
}

// AccountLogout removes this server's account credential.
func AccountLogout() error {
	dir := daemon.ConsoleDir()
	if _, err := cloudauth.LoadCredential(dir); err != nil {
		fmt.Println("This server is not signed in to a Console account.")
		return nil
	}
	if err := cloudauth.ClearCredential(dir); err != nil {
		return err
	}
	fmt.Println("Signed out. Remove the server from your account in the app to finish. Restart the daemon: console restart")
	return nil
}

func orDash(s string) string {
	if s == "" {
		return "your account"
	}
	return s
}
