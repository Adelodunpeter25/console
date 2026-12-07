package run

import (
	"fmt"
	"strings"

	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
	"github.com/MoeForge/moego/base64"
)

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
