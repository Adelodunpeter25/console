// Package secrets hides stored credentials in anything that reaches the model
// or the chat history.
package secrets

import (
	"os"
	"path/filepath"
	"reflect"
	"sort"
	"strings"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/accounts"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
)

const placeholder = "[redacted]"

// minSecretLen keeps short values out: redacting a common short word would
// blank ordinary text everywhere it appears.
const minSecretLen = 8

// secretValues returns every stored sign-in value worth scrubbing: the
// GitHub token, every account of every OAuth provider (active or not, since
// a command can read any of their files), the legacy single-file logins, and
// the env-token overrides a remote env would otherwise hand over. Values are
// trimmed, deduped, and sorted longest first so a longer secret wins over
// a substring of it.
//
// It reads on every call so connecting, disconnecting, or rotating a
// credential takes effect at once; the loaders are cheap file reads and
// the account store is a small local query.
func secretValues() []string {
	seen := map[string]bool{}
	var out []string
	add := func(v string) {
		v = strings.TrimSpace(v)
		if len(v) < minSecretLen || seen[v] {
			return
		}
		seen[v] = true
		out = append(out, v)
	}
	if cred, err := github.LoadCredentialCached(); err == nil {
		add(cred.Token)
	}
	// Credential files are read directly rather than through the provider
	// loaders: those packages reach the agent loop, which reaches this one,
	// so importing them would be a cycle. The shapes below mirror the
	// providers on-disk format; a field that is not a secret never lands here.
	readFile := func(path string) {
		raw, err := os.ReadFile(path)
		if err != nil {
			return
		}
		var m map[string]any
		if json.Unmarshal(raw, &m) != nil {
			return
		}
		for _, key := range []string{"access_token", "refresh_token", "refreshToken", "refresh", "token"} {
			if v, ok := m[key].(string); ok {
				add(v)
			}
		}
	}
	if all, err := accounts.All(); err == nil {
		for provider, list := range all {
			for _, acct := range list {
				readFile(accounts.CredentialPath(provider, acct.ID))
			}
		}
	}
	// Legacy single-file logins, where the provider file lives when no
	// account store row exists. Paths mirror providers/shared.CredentialPath
	// and utils.GitHubCredentialsPath resolution (env override or storage).
	home, _ := os.UserHomeDir()
	for _, legacy := range []struct{ envKey, file string }{
		{"CLAUDE_CREDENTIALS_PATH", "claude-creds.json"},
		{"CODEX_CREDENTIALS_PATH", "codex-creds.json"},
		{"DEVIN_CREDENTIALS_PATH", "devin-creds.json"},
		{"ANTIGRAVITY_CREDENTIALS_PATH", "antigravity-creds.json"},
	} {
		path := os.Getenv(legacy.envKey)
		if path == "" {
			path = filepath.Join(home, ".console", legacy.file)
		}
		readFile(path)
	}
	// Env-token overrides: a remote env or printenv would hand these over
	// verbatim, and they outrank every stored credential.
	for _, key := range []string{
		"CLAUDE_OAUTH_TOKEN", "ANTHROPIC_OAUTH_TOKEN",
		"OPENAI_CODEX_OAUTH_TOKEN", "DEVIN_API_KEY",
	} {
		add(os.Getenv(key))
	}
	// The JSON-escaped form of each value is itself a secret: it is how the
	// value appears inside a JSON string, where the raw form may not match.
	for _, v := range append([]string{}, out...) {
		if raw, err := json.Marshal(v); err == nil {
			add(string(raw[1 : len(raw)-1]))
		}
	}
	sort.Slice(out, func(i, j int) bool { return len(out[i]) > len(out[j]) })
	return out
}

// Redact replaces exact copies of every stored sign-in value.
func Redact(text string) string {
	for _, v := range secretValues() {
		text = strings.ReplaceAll(text, v, placeholder)
	}
	return text
}

// RedactValue is Redact for structured data. The value keeps its type, and is
// returned as is when it holds no secret.
func RedactValue(value any) any {
	if text, ok := value.(string); ok {
		return Redact(text)
	}
	if value == nil {
		return value
	}
	raw, err := json.Marshal(value)
	if err != nil {
		return value
	}
	clean := Redact(string(raw))
	if clean == string(raw) {
		return value
	}
	out := reflect.New(reflect.TypeOf(value))
	if err := json.Unmarshal([]byte(clean), out.Interface()); err != nil {
		return clean
	}
	return out.Elem().Interface()
}

// Stream is Redact for text that arrives in pieces, where a secret can be
// split between two of them.
type Stream struct {
	held string
}

// Write returns the text that is safe to pass on. An end that could be the
// start of a secret is held back until the next Write or Flush.
func (s *Stream) Write(text string) string {
	values := secretValues()
	if len(values) == 0 {
		return s.held + text
	}
	text = s.held + text
	s.held = ""
	for _, v := range values {
		text = strings.ReplaceAll(text, v, placeholder)
	}
	longest := 0
	for _, v := range values {
		if len(v) > longest {
			longest = len(v)
		}
	}
	for n := min(len(text), longest-1); n > 0; n-- {
		tail := text[len(text)-n:]
		for _, v := range values {
			if strings.HasPrefix(v, tail) {
				s.held = tail
				return text[:len(text)-n]
			}
		}
	}
	return text
}

// Flush returns what is still held back once the text has ended.
func (s *Stream) Flush() string {
	text := s.held
	s.held = ""
	return text
}
