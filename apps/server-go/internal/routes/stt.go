// Speech-to-text routes (/api/stt). Credentials are configured server-side;
// clients only send audio and receive the transcript.
package routes

import (
	"context"
	"errors"
	"github.com/MoeForge/moego/json"
	"io"
	"time"

	"github.com/gofiber/fiber/v3"
	"google.golang.org/protobuf/proto"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jobs"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/stt"
)

// RegisterSttRoutes wires the /api/stt routes onto an app. Exported so tests
// can build a Fiber app with only these routes, mirroring the other domains.
func RegisterSttRoutes(app *fiber.App, client *stt.Client) {
	app.Get("/api/stt/status", func(c fiber.Ctx) error {
		status, err := stt.CurrentStatus()
		if err != nil {
			return sttInternalError(c, err)
		}
		return respondSttStatus(c, status)
	})

	// The key is never returned to a client, so every write carries it again.
	// An omitted provider means Cloudflare, which keeps older clients working.
	app.Put("/api/stt/config", func(c fiber.Ctx) error {
		var req struct {
			Provider  string `json:"provider"`
			AccountID string `json:"accountId"`
			APIKey    string `json:"apiKey"`
			APIToken  string `json:"apiToken"`
		}
		if err := c.Bind().Body(&req); err != nil {
			return fail400(c, errors.New("Invalid request body."))
		}
		apiKey := req.APIKey
		if apiKey == "" {
			apiKey = req.APIToken
		}
		if err := stt.Set(req.Provider, req.AccountID, apiKey); err != nil {
			if errors.Is(err, stt.ErrEmptyAccountID) || errors.Is(err, stt.ErrEmptyAPIKey) || errors.Is(err, stt.ErrSwappedCredentials) || errors.Is(err, stt.ErrUnknownProvider) {
				return fail400(c, err)
			}
			return sttInternalError(c, err)
		}
		status, err := stt.CurrentStatus()
		if err != nil {
			return sttInternalError(c, err)
		}
		return respondSttConfig(c, status, false)
	})

	// Switching provider does not resend a key: the stored credential stays
	// where it is and only the active choice changes.
	app.Post("/api/stt/active", func(c fiber.Ctx) error {
		var req struct {
			Provider string `json:"provider"`
		}
		if err := c.Bind().Body(&req); err != nil {
			return fail400(c, errors.New("Invalid request body."))
		}
		if err := stt.SetActive(req.Provider); err != nil {
			if errors.Is(err, stt.ErrUnknownProvider) || errors.Is(err, stt.ErrProviderNotConfigured) {
				return fail400(c, err)
			}
			return sttInternalError(c, err)
		}
		status, err := stt.CurrentStatus()
		if err != nil {
			return sttInternalError(c, err)
		}
		return respondSttConfig(c, status, false)
	})

	app.Delete("/api/stt/config", func(c fiber.Ctx) error {
		if err := stt.Clear(); err != nil {
			return sttInternalError(c, err)
		}
		status, err := stt.CurrentStatus()
		if err != nil {
			return sttInternalError(c, err)
		}
		return respondSttConfig(c, status, true)
	})

	app.Post("/api/stt/transcribe", func(c fiber.Ctx) error {
		file, err := c.FormFile("audio")
		if err != nil {
			return fail400(c, errors.New("An audio file is required in the 'audio' field."))
		}
		if file.Size > int64(stt.MaxAudioBytes) {
			return sttAudioTooLarge(c)
		}
		f, err := file.Open()
		if err != nil {
			return fail400(c, errors.New("Could not read the audio file."))
		}
		defer f.Close()
		audio, err := io.ReadAll(io.LimitReader(f, int64(stt.MaxAudioBytes)+1))
		if err != nil {
			return fail400(c, errors.New("Could not read the audio file."))
		}
		if len(audio) > stt.MaxAudioBytes {
			return sttAudioTooLarge(c)
		}

		contentType, filename := file.Header.Get("Content-Type"), file.Filename
		return runOrStart(c, "transcribe", "", func(jobs.Report) jobs.Outcome {
			text, err := client.TranscribeFile(context.Background(), audio, contentType, filename)
			switch {
			case err == nil:
			case errors.Is(err, stt.ErrEmptyAudio), errors.Is(err, stt.ErrNotConfigured), errors.Is(err, stt.ErrTinyASRNotReady):
				return jobFailed(fiber.StatusBadRequest, err)
			case errors.Is(err, stt.ErrAudioTooLarge):
				return jobFailed(fiber.StatusRequestEntityTooLarge, err)
			default:
				return jobFailed(fiber.StatusBadGateway, err)
			}
			status, err := stt.CurrentStatus()
			if err != nil {
				return jobFailed(fiber.StatusInternalServerError, err)
			}
			raw, err := protoMarshal.Marshal(&consolev1.SttTranscript{Text: text, Model: status.Model})
			if err != nil {
				return jobFailed(fiber.StatusInternalServerError, errors.New("encode failed"))
			}
			return jobOK(json.RawMessage(raw))
		})
	})
}

func sttStatusToProto(status stt.Status) *consolev1.SttStatus {
	out := &consolev1.SttStatus{
		Configured:    proto.Bool(status.Configured),
		Model:         status.Model,
		MaxAudioBytes: uint32(status.MaxAudioBytes),
	}
	if status.TinyASRState != "" {
		out.TinyasrState = proto.String(status.TinyASRState)
		out.TinyasrPercent = proto.Uint32(uint32(status.TinyASRPercent))
	}
	if status.TinyASRStateErr != "" {
		out.TinyasrError = proto.String(status.TinyASRStateErr)
	}
	if status.Source != "" {
		out.Source = proto.String(status.Source)
	}
	if status.AccountID != "" {
		out.AccountId = proto.String(status.AccountID)
	}
	if !status.UpdatedAt.IsZero() {
		out.UpdatedAt = proto.String(status.UpdatedAt.UTC().Format(time.RFC3339))
	}
	for _, account := range status.Accounts {
		entry := &consolev1.SttAccountStatus{
			Provider: account.Provider,
			Active:   account.Active,
		}
		if account.AccountID != "" {
			entry.AccountId = proto.String(account.AccountID)
		}
		if account.Source != "" {
			entry.Source = proto.String(account.Source)
		}
		if !account.UpdatedAt.IsZero() {
			entry.UpdatedAt = proto.String(account.UpdatedAt.UTC().Format(time.RFC3339))
		}
		out.Accounts = append(out.Accounts, entry)
	}
	return out
}

func respondSttStatus(c fiber.Ctx, status stt.Status) error {
	raw, err := protoMarshal.Marshal(sttStatusToProto(status))
	if err != nil {
		return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
	}
	return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
}

func respondSttConfig(c fiber.Ctx, status stt.Status, removed bool) error {
	raw, err := protoMarshal.Marshal(&consolev1.SetSttConfigResponse{
		Status:  sttStatusToProto(status),
		Removed: removed,
	})
	if err != nil {
		return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
	}
	return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
}

func sttAudioTooLarge(c fiber.Ctx) error {
	return c.Status(fiber.StatusRequestEntityTooLarge).JSON(fiber.Map{"success": false, "error": stt.ErrAudioTooLarge.Error()})
}

func sttInternalError(c fiber.Ctx, err error) error {
	return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error()})
}
