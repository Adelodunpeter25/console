package integrations

import (
	"context"
	"errors"
	"fmt"
	"path/filepath"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/stt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/tinyasr"
)

// ErrTinyASRPlatformUnsupported marks platforms with no shared library
// build. Routes map it to 400 (fix by hand) rather than 502.
var ErrTinyASRPlatformUnsupported = errors.New("TinyASR is not supported on this platform; use a cloud speech-to-text provider instead")

// CheckTinyASR reports whether the TinyASR model pack is installed on this
// server. The shared library ships with the Console server install; this
// row tracks the model, which the Install button downloads. A missing
// library still reports the model honestly — the STT provider names the
// library fix when transcription is attempted.
func CheckTinyASR() IntegrationInfo {
	info := IntegrationInfo{
		ID:          "tinyasr",
		Name:        "TinyASR",
		Description: "Free speech-to-text on this server (English). No API key; transcribes dictation locally instead of a paid cloud Whisper.",
		InstallURL:  "https://huggingface.co/TelegramMessenger/TinyASR",
		InstallHint: "Install downloads the English model to this server.",
	}
	if stt.TinyASRInstalled() {
		info.Installed = true
		info.Path = filepath.Join(stt.TinyASRModelDir(), "en-es-it-pt.tzf")
		if v := tinyasr.Version(); v != 0 {
			info.Version = fmt.Sprintf("%d", v)
		}
	}
	if dl := stt.TinyASRDownloadStatus(); dl.State == "downloading" {
		info.InstallPercent = dl.Percent
	}
	return info
}

// InstallTinyASR downloads the model pack to this server. A no-op when the
// pack is already present, matching the other installers' contract.
func InstallTinyASR(ctx context.Context) (IntegrationInfo, error) {
	if stt.TinyASRInstalled() {
		return CheckTinyASR(), nil
	}
	if err := stt.InstallTinyASRModel(ctx, nil); err != nil {
		return IntegrationInfo{}, err
	}
	info := CheckTinyASR()
	if !info.Installed {
		return IntegrationInfo{}, errors.New("tinyasr model download finished but the model files are incomplete; try Install again")
	}
	return info, nil
}
