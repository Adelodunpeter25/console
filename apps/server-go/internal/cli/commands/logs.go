// Logs command - tail daemon logs.
package commands

import (
	"bufio"
	"fmt"
	"io"
	"math"
	"os"
	"os/signal"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
)

// LogsOptions configures log tailing: follow streams, lines caps output.
type LogsOptions struct {
	Follow bool
	Lines  string
	// Raw prints each line exactly as the daemon wrote it (JSON), for piping
	// into jq. The default humanises: a wall-clock stamp, level and message,
	// which is what someone reading a terminal actually wants.
	Raw bool
}

// tailPoll is how often a following reader re-checks the file for new bytes.
// The daemon appends and flushes per record, so a short idle poll is cheap
// and keeps output prompt without a filesystem watcher.
const tailPoll = 150 * time.Millisecond

// LogsDaemon shows the last N lines of the daemon log, or follows it.
func LogsDaemon(options LogsOptions) error {
	if err := daemon.EnsureConsoleDir(); err != nil {
		return err
	}
	logFile := daemon.LogFilePath()
	// A daemon may be running in the other storage mode; its pid file names
	// the directory its log lives in, which is not necessarily this CLI's.
	if status := daemon.GetStatus(); status.Running && status.Dir != "" {
		logFile = filepath.Join(status.Dir, "logs", "daemon.log")
	}
	fi, err := os.Stat(logFile)
	if err != nil {
		fmt.Println("No log file found")
		fmt.Println("Daemon may not have been started yet")
		fmt.Println("Run 'console start' to start the daemon")
		os.Exit(1)
	}

	lines := options.Lines
	if lines == "" {
		lines = "50"
	}
	n, err := parseLineCount(lines)
	if err != nil {
		return err
	}

	if options.Follow {
		fmt.Fprintf(os.Stderr, "Tailing %s (Ctrl+C to exit)\n", logFile)
	}

	// Read in-process rather than shelling out to `tail`, which does not
	// exist on Windows and would make `console logs` a no-op there.
	offset, err := printTail(logFile, fi.Size(), n, options.Raw)
	if err != nil {
		return err
	}
	if !options.Follow {
		return nil
	}
	return follow(logFile, offset, options.Raw)
}

// TrimLogs rolls the daemon log over on demand: the current file becomes
// daemon.log.1 and a fresh one starts, which is what a user actually wants
// when a debugging session has filled the log with noise.
func TrimLogs() error {
	if err := daemon.TrimLogFile(); err != nil {
		return err
	}
	fmt.Printf("Rolled %s over to %s.1\n", daemon.LogFilePath(), daemon.LogFilePath())
	return nil
}

// parseLineCount accepts a plain count or tail's "+N" form for "from line N".
func parseLineCount(raw string) (int, error) {
	trimmed := strings.TrimSpace(raw)
	if from, ok := strings.CutPrefix(trimmed, "+"); ok {
		n, err := strconv.Atoi(from)
		if err != nil || n < 1 {
			return 0, fmt.Errorf("invalid line count %q", raw)
		}
		return n, nil
	}
	n, err := strconv.Atoi(trimmed)
	if err != nil || n < 0 {
		return 0, fmt.Errorf("invalid line count %q", raw)
	}
	if n == 0 {
		n = 50
	}
	return n, nil
}

// printTail writes the last n lines of the file and returns the offset just
// past what it printed, so a follow can continue from exactly there.
//
// The file is read as a window rather than in full: daemon logs grow without
// a bound, and a 500 MB log should not be loaded to show 50 lines.
func printTail(path string, size int64, n int, raw bool) (int64, error) {
	f, err := os.Open(path)
	if err != nil {
		return 0, err
	}
	defer f.Close()

	const window = 256 << 10
	start := size - window
	if start < 0 {
		start = 0
	}
	buf := make([]byte, size-start)
	if _, err := f.ReadAt(buf, start); err != nil && err != io.EOF {
		return 0, err
	}
	// A mid-line start would print a torn first record; drop it.
	if start > 0 {
		if i := strings.IndexByte(string(buf), '\n'); i >= 0 {
			buf = buf[i+1:]
		}
	}
	all := strings.Split(strings.TrimRight(string(buf), "\n"), "\n")
	if len(all) > n {
		all = all[len(all)-n:]
	}
	for _, line := range all {
		if line == "" {
			continue
		}
		fmt.Println(formatLogLine(line, raw))
	}
	return size, nil
}

// follow streams everything appended after offset until the process is
// interrupted.
func follow(path string, offset int64, raw bool) error {
	sig := make(chan os.Signal, 1)
	signal.Notify(sig, os.Interrupt)
	defer signal.Stop(sig)

	f, err := os.Open(path)
	if err != nil {
		return err
	}
	defer f.Close()
	if _, err := f.Seek(offset, io.SeekStart); err != nil {
		return err
	}
	reader := bufio.NewReader(f)
	for {
		select {
		case <-sig:
			return nil
		default:
		}
		line, err := reader.ReadString('\n')
		if line != "" {
			fmt.Println(formatLogLine(strings.TrimRight(line, "\n"), raw))
		}
		if err == io.EOF {
			// A rotated or truncated file leaves us reading a stale handle.
			// Reopen so the stream continues on whatever the daemon writes
			// now instead of silently stalling.
			if reopened, ok := reopenIfRotated(path, f); ok {
				f = reopened
				reader = bufio.NewReader(f)
				continue
			}
			time.Sleep(tailPoll)
			continue
		}
		if err != nil {
			return err
		}
	}
}

// reopenIfRotated swaps in a fresh handle when path no longer names the file
// the old handle reads.
func reopenIfRotated(path string, current *os.File) (*os.File, bool) {
	curInfo, err := current.Stat()
	if err != nil {
		return nil, false
	}
	pathInfo, err := os.Stat(path)
	if err != nil || os.SameFile(curInfo, pathInfo) {
		return nil, false
	}
	fresh, err := os.Open(path)
	if err != nil {
		return nil, false
	}
	_ = current.Close()
	return fresh, true
}

// formatAttr renders one attribute value compactly. encoding/json decodes
// every number as a float64, so a plain %v turns a token count into
// "1.250176e+06"; whole numbers are printed as integers instead.
func formatAttr(v any) string {
	switch val := v.(type) {
	case float64:
		if val == math.Trunc(val) && math.Abs(val) < 1e15 {
			return strconv.FormatInt(int64(val), 10)
		}
		return strconv.FormatFloat(val, 'g', -1, 64)
	case string:
		return val
	default:
		return fmt.Sprint(val)
	}
}

// formatLogLine renders one daemon log record for a terminal.
//
// The daemon writes slog JSON. Raw is available for jq, but the common case
// is a human reading a terminal, so the default keeps the time, level,
// message and any short attributes and drops the noise.
func formatLogLine(line string, raw bool) string {
	if raw || !strings.HasPrefix(strings.TrimSpace(line), "{") {
		return line
	}
	var rec map[string]any
	if err := json.Unmarshal([]byte(line), &rec); err != nil {
		return line
	}
	msg, _ := rec["msg"].(string)
	if msg == "" {
		return line
	}
	ts, _ := rec["time"].(string)
	if t, err := time.Parse(time.RFC3339Nano, ts); err == nil {
		ts = t.Local().Format("15:04:05.000")
	}
	level, _ := rec["level"].(string)
	if level == "" {
		level = "INFO"
	}
	if level == "INFO" {
		level = "  "
	}
	var attrs []string
	for k, v := range rec {
		switch k {
		case "time", "level", "msg":
			continue
		}
		attrs = append(attrs, k+"="+formatAttr(v))
	}
	sort.Strings(attrs)
	out := fmt.Sprintf("%s %-5s %s", ts, level, msg)
	if len(attrs) > 0 {
		out += "  " + strings.Join(attrs, " ")
	}
	return out
}
