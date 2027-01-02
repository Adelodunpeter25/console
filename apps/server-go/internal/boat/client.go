// Minimal client for the boat.dev Public API v1, used by the sandbox spike.
// Base URL is https://boat.dev/api/v1; BOAT_API_BASE can point at a local
// test server. API keys are bearer tokens and never appear in responses here.
package boat

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strings"
	"time"
)

const DefaultBaseURL = "https://boat.dev/api/v1"

var ErrNoAPIKey = errors.New("BOAT_API_KEY is required")

type Client struct {
	BaseURL    string
	APIKey     string
	HTTPClient *http.Client
}

func NewClient(apiKey, baseURL string) (*Client, error) {
	if apiKey == "" {
		return nil, ErrNoAPIKey
	}
	if baseURL == "" {
		baseURL = DefaultBaseURL
	}
	if baseURL = strings.TrimRight(baseURL, "/"); !strings.HasPrefix(baseURL, "http://") && !strings.HasPrefix(baseURL, "https://") {
		return nil, fmt.Errorf("invalid BOAT_API_BASE %q", baseURL)
	}
	return &Client{
		BaseURL:    baseURL,
		APIKey:     apiKey,
		HTTPClient: &http.Client{Timeout: 60 * time.Second},
	}, nil
}

// APIError carries boat's structured error envelope so callers can report
// billing, limit and readiness failures without guessing from status codes.
type APIError struct {
	Status    int
	Code      string
	Message   string
	RequestID string
}

func (e *APIError) Error() string {
	if e.Code != "" {
		return fmt.Sprintf("boat API %d %s: %s", e.Status, e.Code, e.Message)
	}
	return fmt.Sprintf("boat API %d: %s", e.Status, e.Message)
}

func (e *APIError) Retryable() bool {
	switch e.Code {
	case "sandbox_starting", "machine_not_running", "sandbox_not_ready",
		"idempotency_in_progress", "no_ready_machine", "rate_limited", "limit_reached":
		return true
	}
	return e.Status >= 500 || e.Status == http.StatusTooManyRequests
}

type Sandbox struct {
	ID           string            `json:"id"`
	Name         string            `json:"name"`
	State        string            `json:"state"`
	Error        *string           `json:"error"`
	Type         string            `json:"type"`
	Labels       map[string]string `json:"labels"`
	Hydrated     bool              `json:"hydrated"`
	Snapshotable bool              `json:"snapshotAvailable"`
}

type CreateOptions struct {
	IdempotencyKey string
	Type           string // small, default, large, xlarge
	TTLSeconds     *int   // nil disables auto-stop
	Labels         map[string]string
	FailFast       bool              // 503 no_ready_machine in ~1.5s instead of waiting for provisioning
	Files          map[string]string // small files written by boat before it reports ready (32 files, 256 KB)
	SetupScript    string            // shell script run after ready, in the background
}

type CommandOptions struct {
	Command        string
	Cwd            string
	Env            map[string]string
	TimeoutSeconds int
	Detached       bool
	Stream         bool
}

type StreamFrame struct {
	Type      string `json:"type"`
	Data      string `json:"data"`
	ExitCode  *int   `json:"exitCode"`
	Success   bool   `json:"success"`
	TimedOut  bool   `json:"timedOut"`
	Error     string `json:"error"`
	Message   string `json:"message"`
	Retryable bool   `json:"retryable"`
}

type CommandResult struct {
	ExitCode  *int
	Signal    string
	Stdout    string
	Stderr    string
	TimedOut  bool
	OomKilled bool
	ProcessID int
	Truncated bool
}

type Usage struct {
	Seconds float64 `json:"seconds"`
	Dollars float64 `json:"dollars"`
	Running bool    `json:"running"`
}

type apiResponse struct {
	OK      bool `json:"ok"`
	Type    string `json:"type"`
	Code    string `json:"code"`
	Message string `json:"message"`
	RequestID string `json:"requestId"`
	Error   *struct {
		Code    string `json:"code"`
		Message string `json:"message"`
	} `json:"error"`
	Status int `json:"status"`
}

func (c *Client) do(ctx context.Context, method, path string, body any, extra map[string]string, out any) error {
	var reader io.Reader
	if body != nil {
		raw, err := json.Marshal(body)
		if err != nil {
			return err
		}
		reader = bytes.NewReader(raw)
	}
	req, err := http.NewRequestWithContext(ctx, method, c.BaseURL+path, reader)
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", "Bearer "+c.APIKey)
	req.Header.Set("Accept", "application/json")
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	for k, v := range extra {
		req.Header.Set(k, v)
	}
	resp, err := c.HTTPClient.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	raw, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return err
	}
	if resp.StatusCode >= 400 {
		return parseAPIError(resp.StatusCode, raw)
	}
	if out != nil && len(raw) > 0 {
		if err := json.Unmarshal(raw, out); err != nil {
			return fmt.Errorf("decode boat response: %w", err)
		}
	}
	return nil
}

func parseAPIError(status int, raw []byte) *APIError {
	var envelope apiResponse
	_ = json.Unmarshal(raw, &envelope)
	e := &APIError{Status: status, Code: envelope.ErrorCode(), Message: envelope.Message, RequestID: envelope.RequestID}
	if e.Code == "" {
		e.Code = envelope.Code
	}
	if envelope.ErrorMessage() != "" {
		e.Message = envelope.ErrorMessage()
	}
	if e.Message == "" {
		e.Message = strings.TrimSpace(string(raw))
	}
	return e
}

func (r apiResponse) ErrorCode() string {
	if r.Error != nil {
		return r.Error.Code
	}
	return ""
}

func (r apiResponse) ErrorMessage() string {
	if r.Error != nil {
		return r.Error.Message
	}
	return ""
}

// Create provisions a sandbox with noEnv: true so the account's secrets and
// credentials are never attached to a project copy.
func (c *Client) Create(ctx context.Context, opts CreateOptions) (*Sandbox, error) {
	if opts.Type == "" {
		opts.Type = "default"
	}
	if opts.TTLSeconds == nil {
		ttl := 3600
		opts.TTLSeconds = &ttl
	}
	body := map[string]any{
		"type":       opts.Type,
		"ttlSeconds": opts.TTLSeconds,
		"noEnv":      true,
	}
	if opts.FailFast {
		body["failFast"] = true
	}
	if opts.SetupScript != "" {
		body["setupScript"] = opts.SetupScript
	}
	if len(opts.Labels) > 0 {
		body["labels"] = opts.Labels
	}
	if len(opts.Files) > 0 {
		if len(opts.Files) > 32 {
			return nil, errors.New("boat create accepts at most 32 inline files")
		}
		total := 0
		files := make([]map[string]string, 0, len(opts.Files))
		for p, content := range opts.Files {
			total += len(content)
			files = append(files, map[string]string{"path": p, "content": content})
		}
		if total > 256<<10 {
			return nil, fmt.Errorf("boat create inline files exceed 256 KB (%d bytes)", total)
		}
		body["files"] = files
	}
	headers := map[string]string{}
	if opts.IdempotencyKey != "" {
		headers["Idempotency-Key"] = opts.IdempotencyKey
	}
	var out struct {
		Sandbox Sandbox `json:"sandbox"`
		Status  string  `json:"status"`
	}
	if err := c.do(ctx, http.MethodPost, "/sandboxes", body, headers, &out); err != nil {
		return nil, err
	}
	return &out.Sandbox, nil
}

func (c *Client) Get(ctx context.Context, id string) (*Sandbox, error) {
	var out struct {
		Sandbox Sandbox `json:"sandbox"`
	}
	if err := c.do(ctx, http.MethodGet, "/sandboxes/"+url.PathEscape(id), nil, nil, &out); err != nil {
		return nil, err
	}
	return &out.Sandbox, nil
}

// WaitReady polls the sandbox until it reaches a state that accepts commands.
// The OpenAPI contract requires waiting for ready/idle/running before exec.
func (c *Client) WaitReady(ctx context.Context, id string, timeout time.Duration) (*Sandbox, error) {
	ctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	// Poll quickly: a warm machine reaches ready in ~1s, so a 1s ticker
	// adds up to a full second of idle wait before staging can start.
	ticker := time.NewTicker(200 * time.Millisecond)
	defer ticker.Stop()
	for {
		sb, err := c.Get(ctx, id)
		if err != nil {
			var apiErr *APIError
			if !errors.As(err, &apiErr) || !apiErr.Retryable() {
				return nil, err
			}
		} else {
			switch sb.State {
			case "ready", "idle", "running":
				return sb, nil
			case "error", "cancelled":
				msg := "sandbox failed to provision"
				if sb.Error != nil && *sb.Error != "" {
					msg = *sb.Error
				}
				return sb, fmt.Errorf("%s (state %s)", msg, sb.State)
			}
		}
		select {
		case <-ctx.Done():
			return nil, fmt.Errorf("timed out waiting for boat sandbox %s: %w", id, ctx.Err())
		case <-ticker.C:
		}
	}
}

// UploadURL returns a short-lived signed URL for writing one file without the
// 5 MiB limit of the JSON file API. The URL must be used without Authorization.
func (c *Client) UploadURL(ctx context.Context, id, path string) (string, error) {
	var out struct {
		URL    string `json:"url"`
		Method string `json:"method"`
	}
	err := c.do(ctx, http.MethodPost, "/sandboxes/"+url.PathEscape(id)+"/files/upload-url",
		map[string]string{"path": path}, nil, &out)
	if err != nil {
		return "", err
	}
	if out.URL == "" || out.Method != http.MethodPut {
		return "", fmt.Errorf("boat returned an unexpected upload URL (%q, %q)", out.Method, out.URL)
	}
	return out.URL, nil
}

func (c *Client) PutUpload(ctx context.Context, uploadURL string, r io.Reader, size int64) error {
	req, err := http.NewRequestWithContext(ctx, http.MethodPut, uploadURL, r)
	if err != nil {
		return err
	}
	req.ContentLength = size
	resp, err := c.HTTPClient.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		raw, _ := io.ReadAll(io.LimitReader(resp.Body, 4096))
		return fmt.Errorf("boat upload failed (%d): %s", resp.StatusCode, strings.TrimSpace(string(raw)))
	}
	return nil
}

// RunCommand executes a shell command and returns its output. Boat rejects
// calls made while the sandbox is still starting with a retryable 409.
func (c *Client) RunCommand(ctx context.Context, id string, opts CommandOptions) (*CommandResult, error) {
	body := commandBody(opts)
	var lastErr error
	for attempt := range 3 {
		var out struct {
			Type           string  `json:"type"`
			Success        bool    `json:"success"`
			ExitCode       *int    `json:"exitCode"`
			Signal         *string `json:"signal"`
			Stdout         string  `json:"stdout"`
			Stderr         string  `json:"stderr"`
			TimedOut       bool    `json:"timedOut"`
			OomKilled      bool    `json:"oomKilled"`
			StdoutTruncated bool   `json:"stdoutTruncated"`
			StderrTruncated bool   `json:"stderrTruncated"`
			ProcessID      int     `json:"processId"`
		}
		err := c.do(ctx, http.MethodPost, "/sandboxes/"+url.PathEscape(id)+"/commands", body, nil, &out)
		if err != nil {
			var apiErr *APIError
			if errors.As(err, &apiErr) && apiErr.Retryable() && attempt < 2 {
				lastErr = err
				select {
				case <-ctx.Done():
					return nil, ctx.Err()
				case <-time.After(time.Duration(attempt+1) * time.Second):
					continue
				}
			}
			return nil, err
		}
		if out.Type == "command.started" {
			return &CommandResult{ProcessID: out.ProcessID}, nil
		}
		res := &CommandResult{
			ExitCode: out.ExitCode, Stdout: out.Stdout, Stderr: out.Stderr,
			TimedOut: out.TimedOut, OomKilled: out.OomKilled,
			Truncated: out.StdoutTruncated || out.StderrTruncated, ProcessID: out.ProcessID,
		}
		if out.Signal != nil {
			res.Signal = *out.Signal
		}
		return res, nil
	}
	return nil, lastErr
}

// HostPort exposes a port inside the sandbox on a public HTTPS URL. The URL
// carries a _token query parameter by default; treat it as a secret.
func (c *Client) HostPort(ctx context.Context, id string, port int) (string, error) {
	var out struct {
		URL string `json:"url"`
	}
	err := c.do(ctx, http.MethodPost, "/sandboxes/"+url.PathEscape(id)+"/host",
		map[string]any{"port": port}, nil, &out)
	if err != nil {
		return "", err
	}
	if out.URL == "" {
		return "", errors.New("boat returned an empty hosted port URL")
	}
	return out.URL, nil
}

// Resume brings back an archived sandbox from its snapshot without creating a
// new one: ~0.9 s instead of ~1.7 s, with all files kept.
func (c *Client) Resume(ctx context.Context, id string) (*Sandbox, error) {
	var out struct {
		Sandbox *Sandbox `json:"sandbox"`
		Status  string   `json:"status"`
	}
	if err := c.do(ctx, http.MethodPost, "/sandboxes/"+url.PathEscape(id)+"/resume",
		map[string]any{}, nil, &out); err != nil {
		return nil, err
	}
	return out.Sandbox, nil
}

// StreamCommand keeps one HTTP response open for the duration of a command
// (boat sends heartbeats every 15 s), delivering stdout/stderr frames as they
// are produced instead of paying a fresh round trip per tool call.
func (c *Client) StreamCommand(ctx context.Context, id string, opts CommandOptions, onFrame func(StreamFrame) error) error {
	opts.Stream = true
	body, err := json.Marshal(commandBody(opts))
	if err != nil {
		return err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost,
		c.BaseURL+"/sandboxes/"+url.PathEscape(id)+"/commands", bytes.NewReader(body))
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", "Bearer "+c.APIKey)
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/x-ndjson")
	resp, err := c.HTTPClient.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode >= 400 {
		raw, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
		return parseAPIError(resp.StatusCode, raw)
	}
	scanner := bufio.NewScanner(resp.Body)
	scanner.Buffer(make([]byte, 64<<10), 4<<20)
	for scanner.Scan() {
		line := bytes.TrimSpace(scanner.Bytes())
		if len(line) == 0 {
			continue
		}
		var frame StreamFrame
		if err := json.Unmarshal(line, &frame); err != nil {
			return fmt.Errorf("decode boat command frame: %w", err)
		}
		if frame.Type == "heartbeat" {
			continue
		}
		if frame.Type == "error" {
			msg := frame.Message
			if msg == "" {
				msg = frame.Error
			}
			err := fmt.Errorf("boat command error: %s", msg)
			if frame.Retryable {
				return &APIError{Status: 409, Code: "sandbox_starting", Message: msg}
			}
			return err
		}
		if err := onFrame(frame); err != nil {
			return err
		}
	}
	return scanner.Err()
}

func commandBody(opts CommandOptions) map[string]any {
	body := map[string]any{"command": opts.Command}
	if opts.Cwd != "" {
		body["cwd"] = opts.Cwd
	}
	if len(opts.Env) > 0 {
		body["env"] = opts.Env
	}
	if opts.TimeoutSeconds > 0 {
		body["timeoutSeconds"] = opts.TimeoutSeconds
	}
	if opts.Detached {
		body["detached"] = true
	}
	if opts.Stream {
		body["stream"] = true
	}
	return body
}

func (c *Client) Stop(ctx context.Context, id string) error {
	return c.do(ctx, http.MethodPost, "/sandboxes/"+url.PathEscape(id)+"/stop", nil, nil, nil)
}

// Delete permanently removes the sandbox and its snapshots. Boat requires the
// caller to confirm the exact sandbox id in a header.
func (c *Client) Delete(ctx context.Context, id string) error {
	return c.do(ctx, http.MethodDelete, "/sandboxes/"+url.PathEscape(id), nil,
		map[string]string{"X-Ascii-Confirm-Delete": id}, nil)
}

func (c *Client) Usage(ctx context.Context, id string) (*Usage, error) {
	var out Usage
	if err := c.do(ctx, http.MethodGet, "/sandboxes/"+url.PathEscape(id)+"/usage", nil, nil, &out); err != nil {
		return nil, err
	}
	return &out, nil
}
