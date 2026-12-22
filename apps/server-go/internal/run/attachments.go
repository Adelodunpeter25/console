package run

import (
	"fmt"
	"slices"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
	"github.com/MoeForge/moego/base64"
)

// withImageRefs returns user with image bytes replaced by the same
// "ref:<sha256>" markers history pages carry, so the live stream does not send
// a photo back to the device that just uploaded it. The files are stored first:
// a client may ask for the ref before the message itself is saved. An image
// that cannot be stored stays inline.
func (s *Service) withImageRefs(sessionID string, user loop.UserMessage) loop.UserMessage {
	ref := func(data string) string {
		raw, err := base64.StdEncoding.DecodeString(data)
		if err != nil || len(raw) == 0 {
			return data
		}
		stored, err := s.sessions.StoreImage(sessionID, raw)
		if err != nil || stored == "" {
			return data
		}
		return "ref:" + stored
	}
	user.Attachments = slices.Clone(user.Attachments)
	for i := range user.Attachments {
		user.Attachments[i].Data = ref(user.Attachments[i].Data)
	}
	user.Annotations = slices.Clone(user.Annotations)
	for i := range user.Annotations {
		user.Annotations[i].ImageBase64 = ref(user.Annotations[i].ImageBase64)
	}
	return user
}

// normalizePromptAttachments narrows client image formats to the four types
// accepted by the model providers. It sniffs the bytes so a wrong MIME label
// cannot smuggle an unsupported payload upstream; BMP/TIFF are re-encoded,
// while formats without a standard decoder are rejected before any HTTP call.
func normalizePromptAttachments(items []Attachment) ([]Attachment, error) {
	out := make([]Attachment, 0, len(items))
	for i, item := range items {
		raw, err := base64.StdEncoding.DecodeString(item.Data)
		if err != nil || len(raw) == 0 {
			return nil, fmt.Errorf("attachment %d is not valid base64 image data", i+1)
		}
		mime := imageutil.SniffMime(raw)
		label := strings.TrimSpace(strings.ToLower(item.MimeType))
		if mime == "" {
			switch label {
			case "image/bmp", "image/x-ms-bmp", "image/tiff":
				mime = label
			case "image/jpg":
				mime = "image/jpeg"
			default:
				return nil, fmt.Errorf("attachment %d has unsupported MIME type %q", i+1, item.MimeType)
			}
		}
		if normalized := imageutil.NormalizeProviderMime(mime); normalized != "" {
			out = append(out, Attachment{Data: item.Data, MimeType: normalized})
			continue
		}
		payload, err := imageutil.Fit(raw, mime)
		if err != nil || payload.Mime == "" {
			return nil, fmt.Errorf("attachment %d has format %q that cannot be converted", i+1, item.MimeType)
		}
		out = append(out, Attachment{
			Data:     base64.StdEncoding.EncodeToString(payload.Data),
			MimeType: imageutil.NormalizeProviderMime(payload.Mime),
		})
	}
	return out, nil
}
