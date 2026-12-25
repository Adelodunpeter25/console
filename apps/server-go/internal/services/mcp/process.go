package mcp

import (
	"context"
	"errors"
	"io"
	"os/exec"
	"time"

	sdk "github.com/modelcontextprotocol/go-sdk/mcp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
)

const (
	// exitGrace is how long a server gets to exit once its input closes.
	exitGrace = 3 * time.Second
	// termGrace is how long it gets after each stronger signal.
	termGrace = 2 * time.Second
)

// processTransport runs a stdio server and stops everything it started. The
// SDK's CommandTransport signals only the direct child, which leaves helpers
// behind and, for npx and the like, the real server too.
type processTransport struct {
	cmd *exec.Cmd
}

func (t *processTransport) Connect(ctx context.Context) (sdk.Connection, error) {
	sysproc.OwnGroup(t.cmd)
	stdout, err := t.cmd.StdoutPipe()
	if err != nil {
		return nil, err
	}
	stdin, err := t.cmd.StdinPipe()
	if err != nil {
		return nil, err
	}
	if err := t.cmd.Start(); err != nil {
		return nil, err
	}
	// cmd.Wait closes stdout, so the connection only closes stdin.
	return (&sdk.IOTransport{
		Reader: io.NopCloser(stdout),
		Writer: &processInput{WriteCloser: stdin, cmd: t.cmd},
	}).Connect(ctx)
}

// processInput is a server's stdin. Closing it ends the server: the MCP spec
// asks for a closed input first, then SIGTERM, then SIGKILL.
type processInput struct {
	io.WriteCloser
	cmd *exec.Cmd
}

func (p *processInput) Close() error {
	_ = p.WriteCloser.Close()
	exited := make(chan error, 1)
	go func() { exited <- p.cmd.Wait() }()
	pid := p.cmd.Process.Pid
	for _, step := range []struct {
		signal func(int)
		grace  time.Duration
	}{
		{func(int) {}, exitGrace},
		{sysproc.TermTree, termGrace},
		{sysproc.KillTree, termGrace},
	} {
		step.signal(pid)
		select {
		case err := <-exited:
			sysproc.EndGroup(pid, termGrace)
			return err
		case <-time.After(step.grace):
		}
	}
	return errors.New("mcp server process did not exit")
}
