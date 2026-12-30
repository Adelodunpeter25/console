// Speech-to-text credentials for Cloudflare, Groq and OpenAI: the machine's store
// behind /api/stt.
//
// Credentials belong to the machine, not to a paired client: a token pasted
// from desktop or Android lands in the same 0600 file, and only this server
// ever sends it upstream. There is one account per provider and one active
// provider; saving an account makes it active.
package stt

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
	"github.com/MoeForge/moego/json"
)

const (
	ProviderCloudflare = "cloudflare"
	ProviderGroq       = "groq"
	ProviderOpenAI     = "openai"
	ProviderTinyASR    = "tinyasr"

	// CloudflareModel stays the turbo Whisper variant already used here.
	CloudflareModel = "@cf/openai/whisper-large-v3-turbo"
	// GroqModel is the full large-v3 model: better accuracy on dictation and
	// still free within Groq's published free-plan limits.
	GroqModel = "whisper-large-v3"
	// OpenAIModel is OpenAI's recommended transcription model; the older
	// whisper-1 / gpt-4o transcription models are deprecated.
	OpenAIModel = "gpt-transcribe"
	// TinyASRModel is defined in tinyasr_provider.go ("tinyasr (en)").
	// MaxAudioBytes matches Cloudflare's audio input cap for CPU models. The
	// HTTP route allows a little more than this so multipart overhead does not
	// reject a payload that is itself within the limit.
	MaxAudioBytes = 4 << 20

	SourceStored = "stored"
	SourceEnv    = "env"
)

var (
	// ErrNotConfigured is returned before any network call so an unconfigured
	// server reports the fixable problem instead of an opaque upstream 401.
	ErrNotConfigured         = errors.New("speech-to-text is not configured; add a Cloudflare, Groq, OpenAI or TinyASR account")
	ErrEmptyAccountID        = errors.New("a Cloudflare account ID is required")
	ErrEmptyAPIKey           = errors.New("an API key is required")
	ErrUnknownProvider       = errors.New("unknown speech-to-text provider")
	ErrProviderNotConfigured = errors.New("that speech-to-text provider is not configured")
	ErrSwappedCredentials    = errors.New("that looks like a Cloudflare API token in the account ID field — swap the account ID and API token")
	ErrEmptyAudio            = errors.New("audio is required")
	ErrAudioTooLarge         = fmt.Errorf("audio must be %d MB or smaller", MaxAudioBytes>>20)
)

// StoredAccount is one provider's credential. APIKey is the Cloudflare API
// token, the Groq API key or the OpenAI API key; the field name keeps it neutral.
type StoredAccount struct {
	Provider  string    `json:"provider"`
	AccountID string    `json:"accountId,omitempty"`
	APIKey    string    `json:"apiKey,omitempty"`
	UpdatedAt time.Time `json:"updatedAt"`
}

// Stored is the on-disk config. The legacy fields are read only: an older
// stt.json holds one Cloudflare pair there and is migrated in memory on load.
type Stored struct {
	Accounts       []StoredAccount `json:"accounts,omitempty"`
	ActiveProvider string          `json:"activeProvider,omitempty"`

	LegacyAccountID string    `json:"accountId,omitempty"`
	LegacyAPIToken  string    `json:"apiToken,omitempty"`
	LegacyUpdatedAt time.Time `json:"updatedAt,omitempty"`
}

// Credentials is the resolved credential for one upstream request.
type Credentials struct {
	Provider  string
	AccountID string
	APIKey    string
	Source    string
}

// AccountStatus is the token-free view of one configured provider.
type AccountStatus struct {
	Provider  string
	AccountID string
	Source    string
	UpdatedAt time.Time
	Active    bool
}

// Status is what GET /api/stt/status returns. The top-level credential fields
// describe the active account so older clients keep working.
type Status struct {
	Configured      bool
	Source          string
	AccountID       string
	Model           string
	UpdatedAt       time.Time
	MaxAudioBytes   int
	ActiveProvider  string
	Accounts        []AccountStatus
	TinyASRState    string
	TinyASRPercent  int
	TinyASRStateErr string
}

// Path resolves the store file. CONSOLE_STT_CONFIG_PATH wins (tests, unusual
// deployments), otherwise <console storage>/stt.json.
func Path() string {
	if override := os.Getenv("CONSOLE_STT_CONFIG_PATH"); override != "" {
		return override
	}
	return filepath.Join(utils.ConsoleStorageDir(), "stt.json")
}

// Load reads the stored config. A missing file is an empty config, not an
// error, so "never configured" is the normal first-run state.
func Load() (Stored, error) {
	raw, err := os.ReadFile(Path())
	if err != nil {
		if os.IsNotExist(err) {
			return Stored{}, nil
		}
		return Stored{}, err
	}
	var stored Stored
	if err := json.Unmarshal(raw, &stored); err != nil {
		// A corrupt file must not be silently overwritten, or one bad write
		// would destroy the user's credential.
		return Stored{}, fmt.Errorf("parse speech-to-text config: %w", err)
	}
	return normalize(stored), nil
}

func normalize(stored Stored) Stored {
	accounts := make([]StoredAccount, 0, len(stored.Accounts)+1)
	for _, account := range stored.Accounts {
		if account.Provider == ProviderCloudflare || account.Provider == ProviderGroq || account.Provider == ProviderOpenAI || account.Provider == ProviderTinyASR {
			accounts = append(accounts, account)
		}
	}
	if len(accounts) == 0 && stored.LegacyAccountID != "" && stored.LegacyAPIToken != "" {
		accounts = append(accounts, StoredAccount{
			Provider:  ProviderCloudflare,
			AccountID: stored.LegacyAccountID,
			APIKey:    stored.LegacyAPIToken,
			UpdatedAt: stored.LegacyUpdatedAt,
		})
		stored.ActiveProvider = ProviderCloudflare
	}
	return Stored{Accounts: accounts, ActiveProvider: stored.ActiveProvider}
}

// save writes the store (dir 0700, file 0600). The directory mode is
// re-asserted because ~/.console is created by other subsystems at the process
// umask, which is typically 0755.
func save(stored Stored) error {
	dir := filepath.Dir(Path())
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	if err := os.Chmod(dir, 0o700); err != nil {
		return err
	}
	data, err := json.MarshalIndent(normalize(stored), "", "  ")
	if err != nil {
		return err
	}
	return os.WriteFile(Path(), append(data, '\n'), 0o600)
}

func normalizeProvider(provider string) (string, error) {
	switch strings.ToLower(strings.TrimSpace(provider)) {
	case "", ProviderCloudflare:
		return ProviderCloudflare, nil
	case ProviderGroq:
		return ProviderGroq, nil
	case ProviderOpenAI:
		return ProviderOpenAI, nil
	case ProviderTinyASR:
		return ProviderTinyASR, nil
	default:
		return "", fmt.Errorf("%w: %q", ErrUnknownProvider, provider)
	}
}

func ProviderModel(provider string) string {
	switch provider {
	case ProviderGroq:
		return GroqModel
	case ProviderOpenAI:
		return OpenAIModel
	case ProviderTinyASR:
		return TinyASRModel
	}
	return CloudflareModel
}

// Set stores one provider's credential, replacing that provider's previous
// one, and makes it active. The key is never returned to a client.
func Set(provider, accountID, apiKey string) error {
	provider, err := normalizeProvider(provider)
	if err != nil {
		return err
	}
	accountID = strings.TrimSpace(accountID)
	apiKey = strings.TrimSpace(apiKey)
	if provider == ProviderTinyASR {
		// No key: the account is the choice itself. Selecting TinyASR starts
		// the model download on this server right away.
		EnsureTinyASR(nil)
	} else if apiKey == "" {
		return ErrEmptyAPIKey
	}
	if provider == ProviderCloudflare {
		if accountID == "" {
			return ErrEmptyAccountID
		}
		if strings.HasPrefix(accountID, "cfat_") {
			return ErrSwappedCredentials
		}
	} else if provider != ProviderTinyASR {
		accountID = ""
	}
	stored, err := Load()
	if err != nil {
		return err
	}
	accounts := make([]StoredAccount, 0, len(stored.Accounts)+1)
	for _, account := range stored.Accounts {
		if account.Provider != provider {
			accounts = append(accounts, account)
		}
	}
	accounts = append(accounts, StoredAccount{
		Provider:  provider,
		AccountID: accountID,
		APIKey:    apiKey,
		UpdatedAt: time.Now().UTC(),
	})
	return save(Stored{Accounts: accounts, ActiveProvider: provider})
}

// SetActive changes which stored credential the next transcription uses.
func SetActive(provider string) error {
	if strings.TrimSpace(provider) == "" {
		return ErrUnknownProvider
	}
	provider, err := normalizeProvider(provider)
	if err != nil {
		return err
	}
	stored, err := Load()
	if err != nil {
		return err
	}
	accounts := accountStatuses(stored)
	found := false
	for _, account := range accounts {
		if account.Provider == provider {
			found = true
			break
		}
	}
	if !found {
		return ErrProviderNotConfigured
	}
	stored.ActiveProvider = provider
	return save(stored)
}

// Clear removes the stored accounts and active choice. Removing one that is
// not set succeeds, so a disconnect button is idempotent. Environment
// credentials survive because they are not ours to remove.
func Clear() error {
	if err := os.Remove(Path()); err != nil && !os.IsNotExist(err) {
		return err
	}
	return nil
}

func envCredentials(provider string) (Credentials, bool) {
	switch provider {
	case ProviderCloudflare:
		accountID := strings.TrimSpace(os.Getenv("CLOUDFLARE_ACCOUNT_ID"))
		apiKey := strings.TrimSpace(os.Getenv("CLOUDFLARE_API_TOKEN"))
		if accountID == "" || apiKey == "" {
			return Credentials{}, false
		}
		return Credentials{Provider: provider, AccountID: accountID, APIKey: apiKey, Source: SourceEnv}, true
	case ProviderGroq:
		apiKey := strings.TrimSpace(os.Getenv("GROQ_API_KEY"))
		if apiKey == "" {
			return Credentials{}, false
		}
		return Credentials{Provider: provider, APIKey: apiKey, Source: SourceEnv}, true
	case ProviderOpenAI:
		apiKey := strings.TrimSpace(os.Getenv("OPENAI_API_KEY"))
		if apiKey == "" {
			return Credentials{}, false
		}
		return Credentials{Provider: provider, APIKey: apiKey, Source: SourceEnv}, true
	default:
		return Credentials{}, false
	}
}

func credentialsFor(provider string, stored Stored) (Credentials, bool) {
	if provider == ProviderTinyASR {
		// Keyless: no env credential; the stored account (or the env opt-in)
		// is the whole credential. Status/download state carries the rest.
		if os.Getenv("CONSOLE_STT_PROVIDER") == ProviderTinyASR {
			return Credentials{Provider: provider, Source: SourceEnv}, true
		}
		for _, account := range stored.Accounts {
			if account.Provider == provider {
				return Credentials{Provider: provider, Source: SourceStored}, true
			}
		}
		return Credentials{}, false
	}
	if creds, ok := envCredentials(provider); ok {
		return creds, true
	}
	for _, account := range stored.Accounts {
		if account.Provider == provider {
			return Credentials{
				Provider:  provider,
				AccountID: account.AccountID,
				APIKey:    account.APIKey,
				Source:    SourceStored,
			}, true
		}
	}
	return Credentials{}, false
}

// Resolve returns the credential the next upstream call must use. The stored
// active choice wins; with no choice, Cloudflare keeps its historical default.
func Resolve() (Credentials, error) {
	stored, err := Load()
	if err != nil {
		return Credentials{}, err
	}
	accounts := accountStatuses(stored)
	if len(accounts) == 0 {
		return Credentials{}, ErrNotConfigured
	}
	provider := activeProvider(stored.ActiveProvider, accounts)
	creds, ok := credentialsFor(provider, stored)
	if !ok {
		return Credentials{}, ErrNotConfigured
	}
	return creds, nil
}

func accountStatuses(stored Stored) []AccountStatus {
	accounts := make([]AccountStatus, 0, len(stored.Accounts)+4)
	shadowed := map[string]bool{}
	for _, provider := range []string{ProviderCloudflare, ProviderGroq, ProviderOpenAI} {
		if creds, ok := envCredentials(provider); ok {
			accounts = append(accounts, AccountStatus{
				Provider:  provider,
				AccountID: creds.AccountID,
				Source:    SourceEnv,
			})
			shadowed[provider] = true
		}
	}
	for _, account := range stored.Accounts {
		if account.Provider == ProviderTinyASR {
			continue // appended separately below (keyless, with download state)
		}
		if shadowed[account.Provider] {
			continue
		}
		accounts = append(accounts, AccountStatus{
			Provider:  account.Provider,
			AccountID: account.AccountID,
			Source:    SourceStored,
			UpdatedAt: account.UpdatedAt,
		})
	}
	appendTinyASRAccount(&accounts, stored)
	active := activeProvider(stored.ActiveProvider, accounts)
	for i := range accounts {
		accounts[i].Active = accounts[i].Provider == active
	}
	return accounts
}

func activeProvider(preferred string, accounts []AccountStatus) string {
	for _, provider := range []string{preferred, ProviderCloudflare, ProviderGroq, ProviderOpenAI, ProviderTinyASR} {
		for _, account := range accounts {
			if account.Provider == provider {
				return provider
			}
		}
	}
	return ProviderCloudflare
}

// appendTinyASRAccount adds the keyless TinyASR account when it is stored
// or opted into via CONSOLE_STT_PROVIDER. Its download state rides on Status.
func appendTinyASRAccount(accounts *[]AccountStatus, stored Stored) bool {
	for _, account := range stored.Accounts {
		if account.Provider != ProviderTinyASR {
			continue
		}
		*accounts = append(*accounts, AccountStatus{
			Provider:  ProviderTinyASR,
			Source:    SourceStored,
			UpdatedAt: account.UpdatedAt,
		})
		return true
	}
	if os.Getenv("CONSOLE_STT_PROVIDER") == ProviderTinyASR {
		*accounts = append(*accounts, AccountStatus{Provider: ProviderTinyASR, Source: SourceEnv})
		return true
	}
	return false
}

// CurrentStatus reports configured providers without exposing their keys.
// Static fields (model, upload cap) are always present so clients do not
// hardcode them.
func CurrentStatus() (Status, error) {
	stored, err := Load()
	if err != nil {
		return Status{}, err
	}
	accounts := accountStatuses(stored)
	status := Status{
		Configured:     len(accounts) > 0,
		MaxAudioBytes:  MaxAudioBytes,
		ActiveProvider: activeProvider(stored.ActiveProvider, accounts),
		Accounts:       accounts,
	}
	status.Model = ProviderModel(status.ActiveProvider)
	dl := TinyASRDownloadStatus()
	status.TinyASRState = dl.State
	status.TinyASRPercent = dl.Percent
	status.TinyASRStateErr = dl.Error
	if (dl.State == "" || dl.State == "idle") && TinyASRInstalled() {
		status.TinyASRState = "ready"
		status.TinyASRPercent = 100
	}
	// Clients gate the mic on Configured, so a chosen-but-not-ready TinyASR
	// must read as not configured — otherwise the mic looks alive and every
	// dictation fails. The account stays listed (and Active) so settings can
	// show the download; only dictation is muted.
	if status.ActiveProvider == ProviderTinyASR && status.TinyASRState != "ready" {
		status.Configured = false
	}
	for _, account := range accounts {
		if !account.Active {
			continue
		}
		status.Source = account.Source
		status.AccountID = account.AccountID
		status.UpdatedAt = account.UpdatedAt
		break
	}
	return status, nil
}
