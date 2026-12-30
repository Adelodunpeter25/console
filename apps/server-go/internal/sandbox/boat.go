package sandbox

import (
	"context"
	"fmt"
	"net/http"
	"net/url"
	"os"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/boat"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// boatProvider is the first SandboxProvider. Everything specific to boat lives
// here; install/bootstrap/bridge and the host proxy stay provider-neutral.
type boatProvider struct {
	client *boat.Client
}

func NewBoat(apiKey, baseURL string) (Provider, error) {
	client, err := boat.NewClient(apiKey, baseURL)
	if err != nil {
		return nil, err
	}
	return &boatProvider{client: client}, nil
}

func (p *boatProvider) ID() string { return "boat" }

func (p *boatProvider) Create(ctx context.Context, spec CreateSpec) (*Instance, error) {
	ttl := spec.TTL
	if ttl <= 0 {
		ttl = 3600
	}
	type archiveJob struct {
		path string
		size int64
		err  error
	}
	cwd := "console/" + utils.RandomCodename()
	var archiveCh chan archiveJob
	if spec.GitHubURL == "" && spec.Source != "" {
		archiveCh = make(chan archiveJob, 1)
		go func() {
			path, size, err := boat.PrepareArchive(spec.Source, cwd)
			archiveCh <- archiveJob{path, size, err}
		}()
	}
	labels := map[string]string{"console_sandbox": "1"}
	if spec.SessionID != "" {
		labels["console_session_id"] = spec.SessionID
	}
	stagedBinary, stagedInstall := "", ""
	if spec.BinaryPath != "" {
		stagedBinary = "/tmp/console-bridge-bin"
	}
	if spec.InstallScriptPath != "" {
		stagedInstall = "/tmp/console-install.sh"
	}
	created, err := p.client.Create(ctx, boat.CreateOptions{
		IdempotencyKey: "console-bridge-" + spec.SessionID + "-" + cwd,
		Type:           spec.MachineType,
		TTLSeconds:     &ttl,
		Labels:         labels,
		FailFast:       true,
		SetupScript:    BootstrapScript(spec.BridgeToken, BridgePort, stagedBinary, stagedInstall),
	})
	if err != nil {
		if archiveCh != nil {
			archive := <-archiveCh
			_ = os.Remove(archive.path)
		}
		return nil, fmt.Errorf("create boat sandbox: %w", err)
	}
	ready, err := p.client.WaitReady(ctx, created.ID, 2*time.Minute)
	if err != nil {
		if archiveCh != nil {
			archive := <-archiveCh
			_ = os.Remove(archive.path)
		}
		_ = p.client.Delete(context.Background(), created.ID)
		return nil, fmt.Errorf("wait for boat sandbox: %w", err)
	}
	if spec.BinaryPath != "" {
		if err := p.uploadBinary(ctx, created.ID, spec.BinaryPath, stagedBinary); err != nil {
			_ = p.client.Delete(context.Background(), created.ID)
			return nil, fmt.Errorf("stage console binary: %w", err)
		}
	}
	if spec.InstallScriptPath != "" {
		if err := p.uploadBinary(ctx, created.ID, spec.InstallScriptPath, stagedInstall); err != nil {
			_ = p.client.Delete(context.Background(), created.ID)
			return nil, fmt.Errorf("stage install script: %w", err)
		}
	}
	if spec.GitHubURL != "" {
		if err := p.client.CloneFromGitHub(ctx, created.ID, spec.GitHubURL, cwd, spec.CloneDepth); err != nil {
			_ = p.client.Delete(context.Background(), created.ID)
			return nil, fmt.Errorf("clone project: %w", err)
		}
	} else if archiveCh != nil {
		archive := <-archiveCh
		if archive.path != "" {
			defer os.Remove(archive.path)
		}
		if archive.err != nil {
			_ = p.client.Delete(context.Background(), created.ID)
			return nil, fmt.Errorf("prepare project archive: %w", archive.err)
		}
		if err := p.client.InstallArchive(ctx, created.ID, archive.path, cwd, archive.size); err != nil {
			_ = p.client.Delete(context.Background(), created.ID)
			return nil, fmt.Errorf("upload project: %w", err)
		}
	}
	return &Instance{ID: created.ID, Provider: p.ID(), Cwd: cwd, State: ready.State}, nil
}

func (p *boatProvider) uploadBinary(ctx context.Context, id, local, remote string) error {
	info, err := os.Stat(local)
	if err != nil {
		return err
	}
	f, err := os.Open(local)
	if err != nil {
		return err
	}
	defer f.Close()
	uploadURL, err := p.client.UploadURL(ctx, id, remote)
	if err != nil {
		return err
	}
	return p.client.PutUpload(ctx, uploadURL, f, info.Size())
}

// Ready polls health from inside the sandbox. Exposing a public URL before the
// service listens issues a cookie for a stale route generation.
func (p *boatProvider) Ready(ctx context.Context, id string, port int) error {
	deadline := time.Now().Add(120 * time.Second)
	for time.Now().Before(deadline) {
		if ctx.Err() != nil {
			return ctx.Err()
		}
		res, err := p.client.RunCommand(ctx, id, boat.CommandOptions{
			Command:        fmt.Sprintf("curl -fsS --max-time 3 http://127.0.0.1:%d/health", port),
			TimeoutSeconds: 5,
		})
		if err == nil && boat.CheckResult(res) == nil && strings.Contains(res.Stdout, `"ok":true`) {
			return nil
		}
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(time.Second):
		}
	}
	return context.DeadlineExceeded
}

func (p *boatProvider) Expose(ctx context.Context, id string, port int) (Endpoint, error) {
	raw, err := p.client.HostPort(ctx, id, port)
	if err != nil {
		return Endpoint{}, fmt.Errorf("expose boat bridge port: %w", err)
	}
	// Boat's protected URL redirects _token to a signed _port_auth cookie that
	// API clients must send on every request. Keep _generation in the query.
	client := &http.Client{
		Timeout:       15 * time.Second,
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}
	resp, err := client.Get(raw)
	if err != nil {
		return Endpoint{}, err
	}
	_ = resp.Body.Close()
	cookie := ""
	for _, c := range resp.Cookies() {
		if c.Name == "_port_auth" {
			cookie = c.Value
		}
	}
	if cookie == "" {
		return Endpoint{}, fmt.Errorf("boat hosted port did not issue _port_auth cookie (%d)", resp.StatusCode)
	}
	u, err := url.Parse(raw)
	if err != nil {
		return Endpoint{}, err
	}
	q := u.Query()
	q.Del("_token")
	u.RawQuery = q.Encode()
	return Endpoint{URL: u.String(), AccessCookie: cookie}, nil
}

func (p *boatProvider) Stop(ctx context.Context, id string) error {
	return p.client.Stop(ctx, id)
}

func (p *boatProvider) Delete(ctx context.Context, id string) error {
	return p.client.Delete(ctx, id)
}
