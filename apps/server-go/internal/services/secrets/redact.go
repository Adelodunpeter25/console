// Package secrets hides stored credentials in anything that reaches the model
// or the chat history.
package secrets

import (
	"reflect"
	"strings"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
)

const placeholder = "[redacted]"

// token is read on every use, so connecting or disconnecting GitHub takes
// effect at once.
func token() string {
	cred, err := github.LoadCredentialCached()
	if err != nil {
		return ""
	}
	return strings.TrimSpace(cred.Token)
}

// Redact replaces exact copies of the stored GitHub token.
func Redact(text string) string {
	value := token()
	if value == "" {
		return text
	}
	return strings.ReplaceAll(text, value, placeholder)
}

// RedactValue is Redact for structured data. The value keeps its type, and is
// returned as is when it holds no secret.
func RedactValue(value any) any {
	if text, ok := value.(string); ok {
		return Redact(text)
	}
	if value == nil || token() == "" {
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
	value := token()
	text = s.held + text
	s.held = ""
	if value == "" {
		return text
	}
	text = strings.ReplaceAll(text, value, placeholder)
	for n := min(len(text), len(value)-1); n > 0; n-- {
		if strings.HasSuffix(text, value[:n]) {
			s.held = text[len(text)-n:]
			return text[:len(text)-n]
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
