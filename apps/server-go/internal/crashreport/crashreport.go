// Package crashreport sends server panics to Sentry.
//
// The DSN is baked in at build time (SENTRY_DSN in CI, or a gitignored
// .env.local for local builds through the Makefile), so forks and plain
// builds stay silent. Only panics are reported: no traces, no breadcrumbs,
// and no request bodies or headers.
package crashreport

import (
	"fmt"
	"os"
	"regexp"
	"runtime/debug"
	"strings"
	"time"

	"github.com/getsentry/sentry-go"
)

// dsn is set by the linker: -ldflags "-X .../crashreport.dsn=<dsn>".
var dsn string

// release identifies the build, so crashes group by version. Set the same way.
var release string

var (
	homePathPattern = regexp.MustCompile(`(/home/|/Users/)[^/\s"']+`)
	urlPattern      = regexp.MustCompile(`https?://\S+`)
	nodePattern     = regexp.MustCompile(`console-iroh://\S+`)
)

// Start initialises the Sentry client. It returns a flush func that must run
// before the process exits, so a crash in the last moments still goes out.
// It is a no-op without a DSN.
func Start() func() {
	if strings.TrimSpace(dsn) == "" {
		return func() {}
	}
	environment := strings.TrimSpace(os.Getenv("CONSOLE_ENV"))
	if environment == "" {
		environment = "production"
	}
	err := sentry.Init(sentry.ClientOptions{
		Dsn:              dsn,
		Release:          release,
		Environment:      environment,
		AttachStacktrace: true,
		SendDefaultPII:   false,
		EnableTracing:    false,
		BeforeSend:       scrubEvent,
	})
	if err != nil {
		return func() {}
	}
	return func() { sentry.Flush(2 * time.Second) }
}

// Recover reports a panic and re-panics with the original value. Use it as
// `defer crashreport.Recover()` at the top of every goroutine that the server
// starts, so a background panic is reported instead of only killing the process.
func Recover() {
	if r := recover(); r != nil {
		Report(r)
		panic(r)
	}
}

// Report sends a recovered panic value to Sentry. Safe when disabled.
func Report(value any) {
	sentry.CurrentHub().Recover(value)
	sentry.Flush(2 * time.Second)
}

// Handler returns a Fiber-compatible recover hook: it reports the panic and
// lets the caller return a 500. Stack is attached by Sentry itself.
func Handler(value any) {
	_ = debug.Stack()
	Report(value)
}

func scrubEvent(event *sentry.Event, _ *sentry.EventHint) *sentry.Event {
	event.Request = nil
	event.User = sentry.User{}
	event.Breadcrumbs = nil
	// The SDK fills this from os.Hostname(), which identifies the machine.
	event.ServerName = ""
	if event.Message != "" {
		event.Message = scrub(event.Message)
	}
	for i := range event.Exception {
		event.Exception[i].Value = scrub(event.Exception[i].Value)
	}
	for i := range event.Threads {
		for j := range event.Threads[i].Stacktrace.Frames {
			frame := &event.Threads[i].Stacktrace.Frames[j]
			frame.AbsPath = scrub(frame.AbsPath)
			frame.Filename = scrub(frame.Filename)
		}
	}
	if event.Exception != nil {
		for i := range event.Exception {
			if event.Exception[i].Stacktrace == nil {
				continue
			}
			for j := range event.Exception[i].Stacktrace.Frames {
				frame := &event.Exception[i].Stacktrace.Frames[j]
				frame.AbsPath = scrub(frame.AbsPath)
				frame.Filename = scrub(frame.Filename)
			}
		}
	}
	return event
}

// scrub removes machine-specific paths, server addresses and iroh node ids.
func scrub(text string) string {
	text = homePathPattern.ReplaceAllString(text, "$1[user]")
	text = nodePattern.ReplaceAllString(text, "[node]")
	text = urlPattern.ReplaceAllString(text, "[url]")
	return text
}

// Describe formats the build identity, for the startup log line.
func Describe() string {
	if release == "" {
		return "unknown"
	}
	return fmt.Sprintf("release=%s", release)
}
