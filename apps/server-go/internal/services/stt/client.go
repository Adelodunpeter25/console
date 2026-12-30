// Transcription clients for Cloudflare Workers AI, Groq and OpenAI. Audio is held in
// memory for the duration of the request and never written to disk; neither
// request nor response bodies are logged, because both can contain user speech.
package stt

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"mime"
	"mime/multipart"
	"net/http"
	"net/url"
	"os"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/shared"
	"github.com/MoeForge/moego/json"
)

// DefaultBaseURL is the Cloudflare API root. Tests and local fakes override it.
const DefaultBaseURL = "https://api.cloudflare.com/client/v4"

// DefaultGroqBaseURL is the OpenAI-compatible Groq API root. GROQ_BASE_URL
// overrides it, as the other providers' base URLs do.
const DefaultGroqBaseURL = "https://api.groq.com/openai/v1"

// DefaultOpenAIBaseURL is the OpenAI API root. OPENAI_BASE_URL overrides it,
// as the other providers' base URLs do.
const DefaultOpenAIBaseURL = "https://api.openai.com/v1"

// Client holds no credential: each call resolves the current stored/env pair,
// so changing the active provider takes effect immediately.
type Client struct {
	cloudflareBaseURL string
	groqBaseURL       string
	openaiBaseURL     string
	http              *http.Client
}

// NewClient builds a client. An empty baseURL selects Cloudflare; tests pass
// a httptest server URL.
func NewClient(baseURL string) *Client {
	return NewClientWithBases(baseURL, "")
}

// NewClientForOpenAI builds a client with an explicit OpenAI base URL (tests).
func NewClientForOpenAI(openaiBaseURL string) *Client {
	c := NewClient("")
	if strings.TrimSpace(openaiBaseURL) != "" {
		c.openaiBaseURL = strings.TrimRight(strings.TrimSpace(openaiBaseURL), "/")
	}
	return c
}

// NewClientWithBases overrides both provider roots, for tests that need to
// exercise either upstream without network access.
func NewClientWithBases(cloudflareBaseURL, groqBaseURL string) *Client {
	cloudflareBaseURL = strings.TrimSpace(cloudflareBaseURL)
	if cloudflareBaseURL == "" {
		cloudflareBaseURL = DefaultBaseURL
	}
	groqBaseURL = strings.TrimSpace(groqBaseURL)
	if groqBaseURL == "" {
		groqBaseURL = strings.TrimSpace(os.Getenv("GROQ_BASE_URL"))
	}
	if groqBaseURL == "" {
		groqBaseURL = DefaultGroqBaseURL
	}
	openaiBaseURL := strings.TrimSpace(os.Getenv("OPENAI_BASE_URL"))
	if openaiBaseURL == "" {
		openaiBaseURL = DefaultOpenAIBaseURL
	}
	return &Client{
		cloudflareBaseURL: strings.TrimRight(cloudflareBaseURL, "/"),
		groqBaseURL:       strings.TrimRight(groqBaseURL, "/"),
		openaiBaseURL:     strings.TrimRight(openaiBaseURL, "/"),
		// Transcription is batch work: a near-limit clip can take a while.
		http: shared.PooledClient(120 * time.Second),
	}
}

// Transcribe sends one audio clip to the active provider and returns its text.
// Errors are safe to show to the user: they never contain an API key.
func (c *Client) Transcribe(ctx context.Context, audio []byte, contentType string) (string, error) {
	return c.TranscribeFile(ctx, audio, contentType, "")
}

// TranscribeFile is Transcribe with the client's original filename. The
// multipart providers identify the format by extension, so the real name
// (dictation.m4a from Android) must survive; empty falls back by content type.
func (c *Client) TranscribeFile(ctx context.Context, audio []byte, contentType, filename string) (string, error) {
	if len(audio) == 0 {
		return "", ErrEmptyAudio
	}
	if len(audio) > MaxAudioBytes {
		return "", ErrAudioTooLarge
	}
	creds, err := Resolve()
	if err != nil {
		return "", err
	}
	switch creds.Provider {
	case ProviderGroq:
		return transcribeGroq(ctx, c.http, c.groqBaseURL, creds.APIKey, audio, contentType, filename)
	case ProviderOpenAI:
		return transcribeOpenAI(ctx, c.http, c.openaiBaseURL, creds.APIKey, audio, filenameFor(contentType, filename))
	case ProviderCloudflare:
		return transcribeCloudflare(ctx, c.http, c.cloudflareBaseURL, creds.AccountID, creds.APIKey, audio, contentType)
	case ProviderTinyASR:
		return c.transcribeViaTinyASR(ctx, audio, contentType, filename)
	default:
		return "", fmt.Errorf("%w: %s", ErrUnknownProvider, creds.Provider)
	}
}

// transcribeViaTinyASR transcribes with the on-server TinyASR model. When
// TinyASR is chosen but not yet ready (library or model missing), dictation
// falls back to the next configured cloud provider rather than failing;
// only with no fallback does it report the install fix.
func (c *Client) transcribeViaTinyASR(ctx context.Context, audio []byte, contentType, filename string) (string, error) {
	text, err := transcribeTinyASR(ctx, audio)
	if err == nil {
		return text, nil
	}
	if !errors.Is(err, ErrTinyASRNotReady) {
		return "", err
	}
	stored, lerr := Load()
	if lerr != nil {
		return "", err
	}
	for _, provider := range []string{ProviderCloudflare, ProviderGroq, ProviderOpenAI} {
		creds, ok := credentialsFor(provider, stored)
		if !ok {
			continue
		}
		switch provider {
		case ProviderGroq:
			return transcribeGroq(ctx, c.http, c.groqBaseURL, creds.APIKey, audio, contentType, filename)
		case ProviderOpenAI:
			return transcribeOpenAI(ctx, c.http, c.openaiBaseURL, creds.APIKey, audio, filenameFor(contentType, filename))
		default:
			return transcribeCloudflare(ctx, c.http, c.cloudflareBaseURL, creds.AccountID, creds.APIKey, audio, contentType)
		}
	}
	return "", err
}

func transcribeCloudflare(ctx context.Context, client *http.Client, baseURL, accountID, apiKey string, audio []byte, contentType string) (string, error) {
	endpoint := fmt.Sprintf(
		"%s/accounts/%s/ai/run/%s",
		baseURL, url.PathEscape(accountID), CloudflareModel,
	)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint, bytes.NewReader(audio))
	if err != nil {
		return "", err
	}
	req.Header.Set("Authorization", "Bearer "+apiKey)
	req.Header.Set("Content-Type", normalizeContentType(contentType))
	req.Header.Set("Accept", "application/json")

	resp, err := client.Do(req)
	if err != nil {
		return "", fmt.Errorf("cloudflare request failed: %w", err)
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return "", fmt.Errorf("read cloudflare response: %w", err)
	}
	if resp.StatusCode < 200 || resp.StatusCode > 299 {
		return "", cloudflareUpstreamError(resp.StatusCode, body)
	}

	var envelope cloudflareResponse
	if err := json.Unmarshal(body, &envelope); err != nil {
		return "", errors.New("cloudflare returned an unreadable response")
	}
	if !envelope.Success {
		return "", fmt.Errorf("cloudflare: %s", errorDetail(envelope.Errors, resp.StatusCode))
	}
	return strings.TrimSpace(envelope.Result.Text), nil
}

// transcribeGroq uses the OpenAI-compatible multipart endpoint. A short hint
// keeps code-editor jargon (file names, CLI flags, library names) in the
// model's vocabulary without changing what the transcript means.
func transcribeGroq(ctx context.Context, client *http.Client, baseURL, apiKey string, audio []byte, contentType, filename string) (string, error) {
	var body bytes.Buffer
	writer := multipart.NewWriter(&body)
	part, err := writer.CreateFormFile("file", filenameFor(contentType, filename))
	if err != nil {
		return "", err
	}
	if _, err := part.Write(audio); err != nil {
		return "", err
	}
	for key, value := range map[string]string{
		"model":  GroqModel,
		"prompt": "Dictation for a code editor. Keep code identifiers, file names, CLI flags and technical terms as spoken.",
	} {
		if err := writer.WriteField(key, value); err != nil {
			return "", err
		}
	}
	if err := writer.Close(); err != nil {
		return "", err
	}

	endpoint := baseURL + "/audio/transcriptions"
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint, &body)
	if err != nil {
		return "", err
	}
	req.Header.Set("Authorization", "Bearer "+apiKey)
	req.Header.Set("Content-Type", writer.FormDataContentType())
	req.Header.Set("Accept", "application/json")

	resp, err := client.Do(req)
	if err != nil {
		return "", fmt.Errorf("groq request failed: %w", err)
	}
	defer resp.Body.Close()
	raw, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return "", fmt.Errorf("read groq response: %w", err)
	}
	if resp.StatusCode < 200 || resp.StatusCode > 299 {
		return "", groqUpstreamError(resp.StatusCode, raw)
	}

	var result struct {
		Text string `json:"text"`
	}
	if err := json.Unmarshal(raw, &result); err != nil {
		return "", errors.New("groq returned an unreadable response")
	}
	return strings.TrimSpace(result.Text), nil
}

// filenameFor picks the upload filename for the multipart providers. An
// explicit client filename wins; otherwise the extension follows the
// declared content type, defaulting to WAV.
func filenameFor(contentType, filename string) string {
	filename = strings.TrimSpace(filename)
	if filename != "" {
		return filename
	}
	switch normalizeContentType(contentType) {
	case "audio/x-m4a", "audio/m4a", "audio/mp4":
		return "dictation.m4a"
	case "audio/mpeg", "audio/mp3":
		return "dictation.mp3"
	case "audio/ogg":
		return "dictation.ogg"
	case "audio/webm":
		return "dictation.webm"
	case "audio/flac":
		return "dictation.flac"
	default:
		return "dictation.wav"
	}
}

// transcribeOpenAI posts to OpenAI's multipart transcription endpoint with
// the best current model. Same prompt hint as Groq: keep code-editor jargon.
func transcribeOpenAI(ctx context.Context, client *http.Client, baseURL, apiKey string, audio []byte, filename string) (string, error) {
	var body bytes.Buffer
	writer := multipart.NewWriter(&body)
	part, err := writer.CreateFormFile("file", filename)
	if err != nil {
		return "", err
	}
	if _, err := part.Write(audio); err != nil {
		return "", err
	}
	for key, value := range map[string]string{
		"model":  OpenAIModel,
		"prompt": "Dictation for a code editor. Keep code identifiers, file names, CLI flags and technical terms as spoken.",
	} {
		if err := writer.WriteField(key, value); err != nil {
			return "", err
		}
	}
	if err := writer.Close(); err != nil {
		return "", err
	}

	endpoint := baseURL + "/audio/transcriptions"
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint, &body)
	if err != nil {
		return "", err
	}
	req.Header.Set("Authorization", "Bearer "+apiKey)
	req.Header.Set("Content-Type", writer.FormDataContentType())
	req.Header.Set("Accept", "application/json")

	resp, err := client.Do(req)
	if err != nil {
		return "", fmt.Errorf("openai request failed: %w", err)
	}
	defer resp.Body.Close()
	raw, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return "", fmt.Errorf("read openai response: %w", err)
	}
	if resp.StatusCode < 200 || resp.StatusCode > 299 {
		return "", openaiUpstreamError(resp.StatusCode, raw)
	}

	var result struct {
		Text string `json:"text"`
	}
	if err := json.Unmarshal(raw, &result); err != nil {
		return "", errors.New("openai returned an unreadable response")
	}
	return strings.TrimSpace(result.Text), nil
}

type cloudflareResponse struct {
	Success bool `json:"success"`
	Result  struct {
		Text string `json:"text"`
	} `json:"result"`
	Errors []cloudflareErrorDetail `json:"errors"`
}

type cloudflareErrorDetail struct {
	Message string `json:"message"`
}

func normalizeContentType(contentType string) string {
	mediaType, _, err := mime.ParseMediaType(contentType)
	if err != nil {
		return "application/octet-stream"
	}
	if strings.HasPrefix(mediaType, "audio/") || mediaType == "application/octet-stream" {
		return mediaType
	}
	return "application/octet-stream"
}

// cloudflareUpstreamError maps the statuses a user can act on to named causes
// and keeps any other detail short enough to surface in a UI.
func cloudflareUpstreamError(status int, body []byte) error {
	var envelope struct {
		Errors []cloudflareErrorDetail `json:"errors"`
	}
	_ = json.Unmarshal(body, &envelope)

	switch status {
	case http.StatusUnauthorized, http.StatusForbidden:
		return fmt.Errorf("cloudflare rejected the API token (HTTP %d)", status)
	case http.StatusTooManyRequests:
		return fmt.Errorf("cloudflare rate limit or quota exceeded (HTTP %d)", status)
	case http.StatusRequestEntityTooLarge:
		return fmt.Errorf("cloudflare rejected the audio as too large (HTTP %d)", status)
	}

	detail := errorDetail(envelope.Errors, status)
	if detail == "" {
		return fmt.Errorf("cloudflare request failed (HTTP %d)", status)
	}
	return fmt.Errorf("cloudflare request failed (HTTP %d): %s", status, detail)
}

// groqUpstreamError follows the same rule with Groq's error envelope.
func groqUpstreamError(status int, body []byte) error {
	var envelope struct {
		Error struct {
			Message string `json:"message"`
		} `json:"error"`
		Message string `json:"message"`
	}
	_ = json.Unmarshal(body, &envelope)

	switch status {
	case http.StatusUnauthorized, http.StatusForbidden:
		return fmt.Errorf("groq rejected the API key (HTTP %d)", status)
	case http.StatusTooManyRequests:
		return fmt.Errorf("groq rate limit or quota exceeded (HTTP %d)", status)
	case http.StatusRequestEntityTooLarge:
		return fmt.Errorf("groq rejected the audio as too large (HTTP %d)", status)
	}

	detail := strings.TrimSpace(envelope.Error.Message)
	if detail == "" {
		detail = strings.TrimSpace(envelope.Message)
	}
	detail = capDetail(detail)
	if detail == "" {
		return fmt.Errorf("groq request failed (HTTP %d)", status)
	}
	return fmt.Errorf("groq request failed (HTTP %d): %s", status, detail)
}

// openaiUpstreamError follows the same rule with OpenAI's error envelope.
func openaiUpstreamError(status int, body []byte) error {
	var envelope struct {
		Error struct {
			Message string `json:"message"`
		} `json:"error"`
		Message string `json:"message"`
	}
	_ = json.Unmarshal(body, &envelope)

	switch status {
	case http.StatusUnauthorized, http.StatusForbidden:
		return fmt.Errorf("openai rejected the API key (HTTP %d)", status)
	case http.StatusTooManyRequests:
		return fmt.Errorf("openai rate limit or quota exceeded (HTTP %d)", status)
	case http.StatusRequestEntityTooLarge:
		return fmt.Errorf("openai rejected the audio as too large (HTTP %d)", status)
	}

	detail := strings.TrimSpace(envelope.Error.Message)
	if detail == "" {
		detail = strings.TrimSpace(envelope.Message)
	}
	detail = capDetail(detail)
	if detail == "" {
		return fmt.Errorf("openai request failed (HTTP %d)", status)
	}
	return fmt.Errorf("openai request failed (HTTP %d): %s", status, detail)
}

// errorDetail returns Cloudflare's first error message, capped so a verbose
// upstream body cannot flood the client.
func errorDetail(details []cloudflareErrorDetail, _ int) string {
	if len(details) == 0 {
		return ""
	}
	return capDetail(details[0].Message)
}

func capDetail(detail string) string {
	detail = strings.TrimSpace(detail)
	if len(detail) > 300 {
		detail = detail[:300]
	}
	return detail
}
