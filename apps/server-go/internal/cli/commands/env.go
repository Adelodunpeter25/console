// Env command - manage provider API keys for the daemon.
// One hidden prompt per known service key, empty input keeps the existing
// value, keys land in ~/.console/env (mode 0600). Piped stdin works too: `echo "$KEY" | console env`.
package commands

import (
	"bufio"
	"fmt"
	"os"
	"os/exec"
	"sort"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
)

// serviceKey is a known service and the env var it reads.
type serviceKey struct {
	service string
	envVar  string
}

// serviceKeys lists the services whose API keys `console env` prompts for.
//
// Only keys the server reads from the environment belong here. Provider
// logins (antigravity, claude, codex, opencode) are OAuth or per-account
// credentials stored elsewhere, not env vars, so they are deliberately
// absent — adding one here would invite an operator to paste a token the
// server never reads.
var serviceKeys = []serviceKey{
	{service: "firecrawl", envVar: "FIRECRAWL_API_KEY"},
	{service: "brave search", envVar: "BRAVE_SEARCH_API_KEY"},
	{service: "groq (speech to text)", envVar: "GROQ_API_KEY"},
	{service: "opencode", envVar: "OPENCODE_API_KEY"},
}

func isValidValue(value string) bool {
	return len(value) > 0 && !strings.ContainsAny(value, "\r\n\"'")
}

// readHiddenLine reads one line without echoing it. Piped input returns the
// first line; a TTY masks typed characters with *.
func readHiddenLine() (string, error) {
	if fi, err := os.Stdin.Stat(); err == nil && fi.Mode()&os.ModeCharDevice == 0 {
		reader := bufio.NewReader(os.Stdin)
		line, _ := reader.ReadString('\n')
		return strings.TrimSpace(line), nil
	}
	restore, err := setRawStty()
	if err != nil {
		// Fall back to a plain (echoed) line read.
		reader := bufio.NewReader(os.Stdin)
		line, _ := reader.ReadString('\n')
		return strings.TrimSpace(line), nil
	}
	defer restore()

	var out []byte
	reader := bufio.NewReader(os.Stdin)
	for {
		b, err := reader.ReadByte()
		if err != nil {
			return strings.TrimSpace(string(out)), nil
		}
		switch b {
		case '\n', '\r', 0x04: // Enter / Ctrl-D
			fmt.Println()
			return strings.TrimSpace(string(out)), nil
		case 0x03: // Ctrl-C
			restore()
			os.Exit(130)
		case 0x7f, 0x08: // Backspace/DEL
			if len(out) > 0 {
				out = out[:len(out)-1]
				fmt.Print("\b \b")
			}
		default:
			out = append(out, b)
			fmt.Print("*")
		}
	}
}

// setRawStty puts stdin into raw, no-echo mode and returns a restore func.
func setRawStty() (func(), error) {
	save, err := exec.Command("stty", "-g").Output()
	if err != nil {
		return nil, err
	}
	state := strings.TrimSpace(string(save))
	if err := exec.Command("stty", "-icanon", "-echo", "min", "1").Run(); err != nil {
		return nil, err
	}
	return func() {
		_ = exec.Command("stty", state).Run()
	}, nil
}

// EnvList prints which known keys are set, redacted. It reads the env file and
// the process environment (the same precedence the daemon applies), and never
// writes anything.
func EnvList() error {
	fromFile := daemon.LoadEnvFile()
	if len(serviceKeys) == 0 {
		fmt.Println("No known service keys.")
		return nil
	}
	for _, sk := range serviceKeys {
		value := os.Getenv(sk.envVar)
		source := "environment"
		if value == "" {
			value = fromFile[sk.envVar]
			source = daemon.EnvFilePath()
		}
		state := "not set"
		if value != "" {
			state = redact(value) + "  (" + source + ")"
		}
		fmt.Printf("%-28s %s\n", sk.envVar, state)
	}
	return nil
}

// EnvSet writes KEY=VALUE pairs without prompting, for scripts and CI.
// Only known keys are accepted: silently storing an unknown variable would
// look like it took effect while nothing reads it.
func EnvSet(pairs []string) error {
	if len(pairs) == 0 {
		return fmt.Errorf("nothing to set: pass KEY=VALUE")
	}
	known := map[string]bool{}
	for _, sk := range serviceKeys {
		known[sk.envVar] = true
	}
	values := map[string]string{}
	for _, pair := range pairs {
		key, value, ok := strings.Cut(pair, "=")
		key = strings.TrimSpace(key)
		if !ok || key == "" {
			return fmt.Errorf("invalid assignment %q: expected KEY=VALUE", pair)
		}
		if !known[key] {
			return fmt.Errorf("unknown key %q; known keys: %s", key, strings.Join(knownKeys(), ", "))
		}
		if !isValidValue(value) {
			return fmt.Errorf("%s: value must be one line with no quotes", key)
		}
		values[key] = value
	}
	if err := daemon.UpsertEnvValues(values); err != nil {
		return err
	}
	fmt.Printf("Saved %d value(s) to %s. Run 'console restart' to apply.\n", len(values), daemon.EnvFilePath())
	return nil
}

// knownKeys lists the accepted env var names, sorted for stable output.
func knownKeys() []string {
	out := make([]string, 0, len(serviceKeys))
	for _, sk := range serviceKeys {
		out = append(out, sk.envVar)
	}
	sort.Strings(out)
	return out
}

// redact keeps enough of a secret to recognise it and no more.
func redact(value string) string {
	if len(value) <= 8 {
		return "****"
	}
	return value[:4] + "…" + value[len(value)-4:]
}

// EnvCommand prompts for each known service key and saves answers.
func EnvCommand() error {
	existing := daemon.LoadEnvFile()
	changed := map[string]string{}

	for _, sk := range serviceKeys {
		has := ""
		if existing[sk.envVar] != "" {
			has = " (already set — Enter to keep)"
		}
		fmt.Printf("%s%s:\n> ", sk.envVar, has)
		value, err := readHiddenLine()
		if err != nil {
			return err
		}
		if value == "" {
			continue
		}
		if !isValidValue(value) {
			fmt.Printf("Skipping %s: value must be one line with no quotes.\n", sk.service)
			continue
		}
		changed[sk.envVar] = value
	}

	if len(changed) == 0 {
		fmt.Println("Nothing changed.")
		return nil
	}
	if err := daemon.UpsertEnvValues(changed); err != nil {
		return err
	}
	fmt.Printf("Saved to %s. Run 'console restart' to apply.\n", daemon.EnvFilePath())
	return nil
}
