// The built-in capabilities: typed /commands that switch on a bundle of tools
// and a reference text for a session. Each is declared once here, and the run
// loop, the slash-command popup and readSkill all read this table, so a
// capability cannot be known to one and missing from another.
package run

import (
	"context"
	"fmt"
	"github.com/MoeForge/moego/json"
	"log/slog"
	"strings"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browseruse"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/console"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/cua"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/github"
"github.com/Adelodunpeter25/console/apps/server-go/internal/services/artifacts"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/simuse"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Capability is one built-in capability.
type Capability struct {
	// Name is the command without the slash (computer-use, visualize, console).
	Name        string
	Description string
	// Text is the reference added to setup while the capability is on.
	Text func() string
	// SlashCommand exposes this capability in the composer's / popup.
	SlashCommand bool
	// Split recognises the typed command in a message (nil when not a /command).
	Split func(text string) (rest string, ok bool)
	// Load adds the capability's tools to a run's registry.
	Load func(s *Service, c *loadContext, registry *tools.Registry) error
	// AgentMayEnable lets the agent switch it on via readSkill. False when only
	// the user may, by typing the command.
	AgentMayEnable bool
	// AlwaysLoaded capabilities have their tools present every turn; only the
	// reference is opt-in.
	AlwaysLoaded bool
	// Tier is the strongest tier of the tools it loads. Modes that deny that
	// tier (plan mode denies exec) neither list nor read the capability.
	Tier tools.ToolTier
	// GatedTools are its always-present tools. Until the reference is on, a
	// call to one is refused and answered with the reference instead.
	GatedTools []string
	// Methods optionally describes the sub-methods exposed by the capability's tools.
	Methods func() []string
	// ReadOnlyCall reports whether a gated call's arguments only observe, so the
	// first call may run right after the reference loads instead of being refused.
	ReadOnlyCall func(arguments json.RawMessage) bool
}

// capabilitySnapshot is the run's view of which references are on. It is read
// once at turn start and updated when the agent switches one on mid-run.
type capabilitySnapshot struct {
	mu sync.RWMutex
	on map[string]bool
}

func (s *Service) capabilitySnapshot(sessionID string) *capabilitySnapshot {
	names, err := s.sessions.Capabilities(sessionID)
	if err != nil {
		slog.Warn("load capabilities failed", "session", sessionID, "error", err)
	}
	caps := &capabilitySnapshot{on: make(map[string]bool, len(names))}
	for _, name := range names {
		caps.on[name] = true
	}
	return caps
}

func (c *capabilitySnapshot) has(name string) bool {
	c.mu.RLock()
	defer c.mu.RUnlock()
	return c.on[name]
}

func (c *capabilitySnapshot) add(name string) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.on[name] = true
}

// loadContext is what a Load needs to know about the run.
type loadContext struct {
	sessionID, projectID, cwd string
	// mode reports the run's current approval mode, which can rise mid-turn.
	mode func() string
	caps *capabilitySnapshot
	// browserHandler is the run's bridge to the desktop's browser, bound at
	// the same place as the low-level browser tool. The browser-use kernel
	// rides it instead of keeping its own connection.
	browserHandler tools.BrowserHandler
	// ask puts a question to the user.
	ask tools.AskHandler
	// files is the chat whose copy of the project calls on other servers use.
	files string
}

// Capabilities lists every built-in capability, in popup order.
var Capabilities = []Capability{
	{
		Name:           "computer-use",
		Description:    "Drive the computer: read app windows and operate them with keyboard and mouse",
		Text:           cua.SkillText,
		SlashCommand:   true,
		Split:          cua.SplitInvocation,
		Tier:           tools.TierExec,
		AgentMayEnable: true,
		Load: func(s *Service, c *loadContext, registry *tools.Registry) error {
			_, err := cua.NewLoader(s.cuaManager, c.sessionID).Load(registry)
			return err
		},
	},
	{
		Name:           "browser-use",
		Description:    "Drive the built-in browser: navigate, observe, extract, and clean up through one JavaScript kernel",
		Text:           browseruse.SkillText,
		AgentMayEnable: true,
		AlwaysLoaded:   true,
		Tier:           tools.TierRead,
		GatedTools:     []string{"browser"},
		Methods:        browseruse.MethodSignatures,
		ReadOnlyCall:   browseruse.ReadOnlyCode,
		Load: func(s *Service, c *loadContext, registry *tools.Registry) error {
			_, err := browseruse.NewLoader(s.browseruseManager, c.sessionID, c.browserHandler).Load(registry)
			return err
		},
	},
	{
		Name:           "artifacts",
		Description:    "Create and revise persistent HTML artifacts: named pages the user can open full-page and the agent updates in place",
		Text:           artifacts.SkillText,
		AgentMayEnable: true,
		AlwaysLoaded:   true,
		Tier:           tools.TierRead,
		Load: func(s *Service, c *loadContext, registry *tools.Registry) error {
			storageDir := ""
			if s != nil && s.sessions != nil {
				storageDir = s.sessions.StorageDir()
			}
			artifactsDir := utils.ProjectArtifactsDir(storageDir, c.projectID)
			previewBrowser := tools.BrowserHandler(nil)
			if s != nil && s.previewBrowserManager != nil {
				previewBrowser = s.previewBrowserManager.HandlerFor(c.sessionID)
			}
			_, err := artifacts.NewLoader(artifacts.Options{Cwd: c.cwd, ArtifactsDir: artifactsDir, SessionID: c.sessionID, Sharer: s.cloudAuth()}, previewBrowser).Load(registry)
			return err
		},
	},
	{
		Name:           "github",
		Description:    "Operate GitHub pull requests, Actions CI, issues, branches and reviews through the github API; attach this session to pull requests you work on. Use this instead of gh or the GitHub API",
		Text:           github.SkillText,
		AgentMayEnable: true,
		AlwaysLoaded:   true,
		Tier:           tools.TierRead,
		Methods:        github.MethodSignatures,
		Load: func(s *Service, c *loadContext, registry *tools.Registry) error {
			if s == nil || s.githubManager == nil {
				return fmt.Errorf("github is unavailable")
			}
			registry.Add(github.NewGitHubTool(s.githubManager, c.sessionID, c.projectID, c.mode), github.NewGitHubResetTool(s.githubManager, c.sessionID))
			return nil
		},
	},
	{
		Name:           "sim",
		Description:    "Control iOS simulators and Android emulators: boot them, read the screen, tap, type, install and launch apps. Use this instead of adb, emulator, xcrun or simctl",
		Text:           simuse.SkillText,
		AgentMayEnable: true,
		AlwaysLoaded:   true,
		Tier:           tools.TierRead,
		GatedTools:     []string{"sim"},
		Methods:        simuse.MethodSignatures,
		Load: func(s *Service, c *loadContext, registry *tools.Registry) error {
			if s == nil || s.simManager == nil {
				return fmt.Errorf("sim is unavailable")
			}
			registry.Add(simuse.NewSimTool(s.simManager, c.sessionID), simuse.NewSimResetTool(s.simManager, c.sessionID))
			return nil
		},
	},
	{
		Name:           "console",
		Description:    "Operate the app through console: create, prompt, wait on and inspect sessions; forward ports; run and inspect project scripts; manage projects, automations and webhooks; inspect models and approval modes. Find methods with console.help() and inspect one with console.describe({name})",
		Text:           console.SkillText,
		AgentMayEnable: true,
		AlwaysLoaded:   true,
		Tier:           tools.TierRead,
		Methods:        console.MethodSignatures,
		Load: func(s *Service, c *loadContext, registry *tools.Registry) error {
			_, err := console.NewLoader(s.consoleManager, c.sessionID, c.projectID, c.cwd, c.mode).Load(registry)
			return err
		},
	},
}

func CapabilityByName(name string) (Capability, bool) {
	for _, c := range Capabilities {
		if strings.EqualFold(c.Name, name) {
			return c, true
		}
	}
	return Capability{}, false
}

// CapabilityDescriptions is the popup's view of the table (only capabilities
// exposed as /commands).
func CapabilityDescriptions() [][2]string {
	out := make([][2]string, 0, len(Capabilities))
	for _, c := range Capabilities {
		if c.SlashCommand {
			out = append(out, [2]string{c.Name, c.Description})
		}
	}
	return out
}

// activateInvoked switches on every capability the user typed in text.
func (s *Service) activateInvoked(sessionID, text string) {
	for _, c := range Capabilities {
		if c.Split == nil {
			continue
		}
		if _, ok := c.Split(text); ok {
			if err := s.sessions.AddCapability(sessionID, c.Name); err != nil {
				slog.Warn("save capability failed", "session", sessionID, "capability", c.Name, "error", err)
			}
		}
	}
}

// enabledCapabilities lists the capabilities switched on for a run, in table
// order so the result is deterministic.
func enabledCapabilities(caps *capabilitySnapshot) []Capability {
	var out []Capability
	for _, c := range Capabilities {
		if caps.has(c.Name) {
			out = append(out, c)
		}
	}
	return out
}

func capabilityNames(list []Capability) []string {
	names := make([]string, len(list))
	for i, c := range list {
		names[i] = c.Name
	}
	return names
}

// loadCapabilities adds the tools of every capability that is on.
func (s *Service) loadCapabilities(lc *loadContext, registry *tools.Registry) []string {
	var failures []string
	for _, c := range Capabilities {
		if !c.AlwaysLoaded && !lc.caps.has(c.Name) {
			continue
		}
		if err := c.Load(s, lc, registry); err != nil {
			failures = append(failures, c.Name+" is unavailable: "+err.Error())
			continue
		}
		for _, name := range c.GatedTools {
			if t, err := registry.Get(name); err == nil {
				registry.Replace(&referenceGate{Tool: t, svc: s, sessionID: lc.sessionID, capability: c, caps: lc.caps})
			}
		}
	}
	return failures
}

// referenceGate refuses a capability's tool until its reference is on, then
// switches it on and returns the reference as the answer. A blind call could
// click or run something, so it never executes; the retry does.
type referenceGate struct {
	tools.Tool
	svc        *Service
	sessionID  string
	capability Capability
	caps       *capabilitySnapshot
}

func (g *referenceGate) Execute(ctx context.Context, arguments json.RawMessage) (any, error) {
	if g.caps.has(g.capability.Name) {
		return g.Tool.Execute(ctx, arguments)
	}
	if err := g.svc.sessions.AddCapability(g.sessionID, g.capability.Name); err != nil {
		return nil, tools.NewToolError("Could not load the %s skill: %v", g.capability.Name, err)
	}
	g.caps.add(g.capability.Name)
	if g.capability.ReadOnlyCall != nil && g.capability.ReadOnlyCall(arguments) {
		return g.Tool.Execute(ctx, arguments)
	}
	return nil, tools.NewToolError("Not run: you called %s before reading the %s skill. It is loaded now; read it and call %s again.\n\n%s",
		g.Name(), g.capability.Name, g.Name(), g.capability.Text())
}

func (g *referenceGate) PlanSafe() bool {
	safe, ok := g.Tool.(tools.PlanSafe)
	return ok && safe.PlanSafe()
}

func (g *referenceGate) Methods() []string {
	if g.capability.Methods != nil {
		return g.capability.Methods()
	}
	if md, ok := g.Tool.(tools.MethodDescriptor); ok {
		return md.Methods()
	}
	return nil
}

// allowedIn reports whether the mode permits the capability's tools.
func (c Capability) allowedIn(mode string) bool {
	return permissions.Resolve(permissions.Mode(mode), c.Tier) != permissions.Deny
}

// BuiltinSkillsSetup lists the built-in skills usable in a mode, so the model
// knows they exist and can read the full reference when a task needs it.
// Gated tools are named in their line; the reference loads on demand.
func BuiltinSkillsSetup(mode string) string {
	var lines []string
	for _, c := range Capabilities {
		if !c.allowedIn(mode) {
			continue
		}
		line := fmt.Sprintf("- %s: %s", c.Name, c.Description)
		if len(c.GatedTools) > 0 {
			line += fmt.Sprintf(" (gated tool: %s)", strings.Join(c.GatedTools, ", "))
		} else if !c.AgentMayEnable {
			line += " (only the user can switch it on: ask them to type /" + c.Name + ")"
		}
		lines = append(lines, line)
	}
	if len(lines) == 0 {
		return ""
	}
	return "# Built-in skills\nBuilt-in skills are available from the first turn. Call readSkill with the name for full rules. Gated tools refuse a first call until you have read the skill.\n<builtin-skills>\n" +
		strings.Join(lines, "\n") + "\n</builtin-skills>"
}

// readSkillCapabilities is what the agent's readSkill sees for one run.
func (s *Service) readSkillCapabilities(lc *loadContext, registry *tools.Registry) func() []tools.Capability {
	return func() []tools.Capability {
		out := make([]tools.Capability, 0, len(Capabilities))
		for _, c := range Capabilities {
			c := c
			if !c.allowedIn(lc.mode()) {
				continue
			}
			tc := tools.Capability{Name: c.Name, Description: c.Description, Text: c.Text(), Active: lc.caps.has(c.Name)}
			if c.AgentMayEnable {
				tc.Activate = func() error {
					if err := s.sessions.AddCapability(lc.sessionID, c.Name); err != nil {
						return err
					}
					lc.caps.add(c.Name)
					// Loading is a no-op for an always-loaded capability, whose
					// tools are present already; registry.Add skips duplicates.
					return c.Load(s, lc, registry)
				}
			}
			out = append(out, tc)
		}
		return out
	}
}
