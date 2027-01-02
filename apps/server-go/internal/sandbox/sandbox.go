// Provider-neutral sandbox interfaces for the host server and the in-VM
// console bridge. A provider only supplies lifecycle and transport (how the
// host reaches the bridge port); the bootstrap, bridge protocol and clients
// are identical for every provider.
package sandbox

import (
	"context"
	"errors"
	"fmt"
	"sort"
	"sync"
)

const (
	BridgePort = 3123
	InstallURL = "https://raw.githubusercontent.com/Adelodunpeter25/console/main/install.sh"
	TokenEnv   = "CONSOLE_BRIDGE_TOKEN"
	SandboxEnv = "CONSOLE_SANDBOX"
)

var ErrUnknownProvider = errors.New("unknown sandbox provider")

// CreateSpec describes one remote workspace provisioned for a session.
type CreateSpec struct {
	SessionID         string
	Source            string // local project folder, used when GitHubURL is empty
	GitHubURL         string // canonical https://github.com/owner/repo.git
	CloneDepth        int    // 0 = full history
	TTL               int    // auto-stop in seconds
	MachineType       string
	BridgeToken       string // short-lived token the in-VM console bridge requires
	BinaryPath        string // optional local console binary to stage (spike; default uses rolling release)
	InstallScriptPath string // optional local install.sh to stage alongside BinaryPath
}

// Instance identifies a provisioned remote workspace.
type Instance struct {
	ID       string
	Provider string
	Cwd      string // workdir relative to the sandbox's /home/user
	State    string
}

// Endpoint is where the host server's reverse proxy reaches the in-VM bridge.
// URL includes the provider's transport token when one is required; Token is
// the console bridge auth token checked by the bridge itself.
type Endpoint struct {
	URL          string
	Token        string // console bridge auth token
	AccessCookie string // provider transport cookie, e.g. boat's _port_auth
}

// Provider is the only surface a new sandbox backend has to implement.
type Provider interface {
	ID() string
	Create(ctx context.Context, spec CreateSpec) (*Instance, error)
	// Ready waits until the in-VM console bridge answers on port.
	Ready(ctx context.Context, id string, port int) error
	Stop(ctx context.Context, id string) error
	Delete(ctx context.Context, id string) error
	Expose(ctx context.Context, id string, port int) (Endpoint, error)
}

var (
	mu        sync.Mutex
	providers = map[string]Provider{}
	instances = map[string]struct {
		Instance Instance
		Endpoint Endpoint
	}{}
)

func Register(p Provider) {
	mu.Lock()
	defer mu.Unlock()
	providers[p.ID()] = p
}

func Get(id string) (Provider, error) {
	mu.Lock()
	defer mu.Unlock()
	p, ok := providers[id]
	if !ok {
		return nil, fmt.Errorf("%w: %s", ErrUnknownProvider, id)
	}
	return p, nil
}

func List() []string {
	mu.Lock()
	defer mu.Unlock()
	out := make([]string, 0, len(providers))
	for id := range providers {
		out = append(out, id)
	}
	sort.Strings(out)
	return out
}

// Save records a provisioned instance and its bridge endpoint for the host
// reverse proxy. Spike limitation: process-local, like WorktreeLaunches.
func Save(inst Instance, endpoint Endpoint) {
	mu.Lock()
	defer mu.Unlock()
	instances[inst.ID] = struct {
		Instance Instance
		Endpoint Endpoint
	}{inst, endpoint}
}

// Lookup returns one instance's bridge endpoint.
func Lookup(id string) (Instance, Endpoint, bool) {
	mu.Lock()
	defer mu.Unlock()
	entry, ok := instances[id]
	return entry.Instance, entry.Endpoint, ok
}

func Remove(id string) {
	mu.Lock()
	defer mu.Unlock()
	delete(instances, id)
}

// BootstrapScript installs the Console multi-call binary and its native sidecars
// from the rolling GitHub release, then starts the in-VM console bridge.
// Boat runs this via setupScript once the sandbox is ready; other providers can
// run the same shell script through their own command or init mechanism.
func BootstrapScript(token string, port int, binaryPath, installPath string) string {
	wait := ""
	env := ""
	if binaryPath != "" {
		wait = fmt.Sprintf("for i in $(seq 1 120); do if [ -f '%s' ] && [ -f '%s' ]; then break; fi; sleep 0.5; done\n", binaryPath, installPath)
		// Export before the pipeline: VAR=x curl | sh does not pass VAR to sh.
		env = fmt.Sprintf("export CONSOLE_BINARY_PATH='%s'\n", binaryPath)
		if installPath != "" {
			env += fmt.Sprintf("export CONSOLE_INSTALL_URL='file://%s'\n", installPath)
		}
	}
	installURL := "${CONSOLE_INSTALL_URL:-" + InstallURL + "}"
	return fmt.Sprintf(`set -e
%s
%s
curl -fsSL "%s" | sh
CONSOLE_SANDBOX=1 %s='%s' nohup "$HOME/.local/bin/console" bridge --port %d > /tmp/console-bridge.log 2>&1 < /dev/null &
`, wait, env, installURL, TokenEnv, token, port)
}
