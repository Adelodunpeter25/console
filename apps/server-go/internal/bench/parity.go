package bench

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"sync"

	mojson "github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browseruse"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/console"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/artifacts"
)

// paritySetup assembles the same Code Mode setup the app sends: base prompt,
// the REPL hint, and the built-in skill catalog. Capability references stay
// out until a skill is read, matching a fresh production session.
func paritySetup(base, hint string) string {
	text := strings.TrimSpace(base + "\n\n" + hint)
	if list := run.BuiltinSkillsSetup(string(permissions.FullAccess)); list != "" {
		text = strings.TrimSpace(text + "\n\n" + list)
	}
	return text
}

// parityState records which capability skills a bench run has read.
type parityState struct {
	mu     sync.Mutex
	active map[string]bool
}

func (s *parityState) on(name string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.active[name]
}

func (s *parityState) set(name string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.active == nil {
		s.active = map[string]bool{}
	}
	s.active[name] = true
}

// parityGate mirrors run.referenceGate: the first call answers with the skill
// reference instead of executing, then the retry runs.
type parityGate struct {
	tools.Tool
	state      *parityState
	capability string
}

func (g *parityGate) Execute(ctx context.Context, arguments mojson.RawMessage) (any, error) {
	if g.state.on(g.capability) {
		return g.Tool.Execute(ctx, arguments)
	}
	g.state.set(g.capability)
	return nil, tools.NewToolError("Not run: you called %s before reading the %s skill. It is loaded now; read it and call %s again.\n\n%s",
		g.Name(), g.capability, g.Name(), g.Text())
}

func (g *parityGate) Text() string {
	for _, c := range run.Capabilities {
		if c.Name == g.capability {
			return c.Text()
		}
	}
	return ""
}

func (g *parityGate) Methods() []string {
	if md, ok := g.Tool.(tools.MethodDescriptor); ok {
		return md.Methods()
	}
	return nil
}

// loadParityTools installs the always-loaded capability tools, their gates and
// a readSkill tool over the same capability table the app uses. External
// managers are nil-safe here: a gate refusal is observable before a capability
// tries to reach a browser or desktop.
func loadParityTools(registry *tools.Registry, state *parityState, sessionID, projectID, cwd string) error {
	mode := func() string { return string(permissions.FullAccess) }
	if _, err := browseruse.NewLoader(browseruse.NewManager(), sessionID, nil).Load(registry); err != nil {
		return fmt.Errorf("browser-use: %w", err)
	}
	if _, err := artifacts.NewLoader(artifacts.Options{Cwd: cwd, ArtifactsDir: filepath.Join(os.TempDir(), "console-bench-artifacts")}, nil).Load(registry); err != nil {
		return fmt.Errorf("render: %w", err)
	}
	registry.Add(github.NewGitHubTool(github.NewManager(), sessionID, projectID, mode), github.NewGitHubResetTool(github.NewManager(), sessionID))
	if _, err := console.NewLoader(console.NewManager(), sessionID, projectID, cwd, mode).Load(registry); err != nil {
		return fmt.Errorf("console: %w", err)
	}

	for _, c := range run.Capabilities {
		if !c.AlwaysLoaded {
			continue
		}
		for _, name := range c.GatedTools {
			tool, err := registry.Get(name)
			if err != nil {
				continue
			}
			registry.Replace(&parityGate{Tool: tool, state: state, capability: c.Name})
		}
	}

	caps := make([]tools.Capability, 0, len(run.Capabilities))
	for _, c := range run.Capabilities {
		c := c
		caps = append(caps, tools.Capability{
			Name:        c.Name,
			Description: c.Description,
			Text:        c.Text(),
			Active:      state.on(c.Name),
			Activate:    func() error { state.set(c.Name); return nil },
		})
	}
	registry.Replace(tools.NewReadSkillTool(func() []tools.Capability { return caps }))
	return nil
}
