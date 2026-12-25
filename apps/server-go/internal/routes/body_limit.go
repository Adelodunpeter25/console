// Request size limits applied before a body is read. The whole body is held in
// memory, so a caller who has not signed in must not be able to send the size a
// signed-in device needs for uploads.
package routes

import (
	"strings"

	"github.com/valyala/fasthttp"
)

const (
	// maxBodyBytes leaves headroom for multipart framing around the 50 MB
	// upload limit.
	maxBodyBytes = 52 << 20
	// maxAnonymousBodyBytes is for requests without a valid device token.
	maxAnonymousBodyBytes = 1 << 20
	// maxWebhookBodyBytes is for webhook deliveries, whose senders have no
	// device token and are only checked once the body is there to verify.
	maxWebhookBodyBytes = 5 << 20
)

// limitBody picks a request's size limit from its headers. The token is only
// looked up for a body over the anonymous limit, or one of unknown length.
func limitBody(manager authManager) func(*fasthttp.RequestHeader) fasthttp.RequestConfig {
	return func(header *fasthttp.RequestHeader) fasthttp.RequestConfig {
		size := header.ContentLength()
		if size >= 0 && size <= maxAnonymousBodyBytes {
			return fasthttp.RequestConfig{}
		}
		scheme, token, _ := strings.Cut(strings.TrimSpace(string(header.Peek("Authorization"))), " ")
		if strings.EqualFold(scheme, "bearer") {
			if _, err := manager.Authenticate(strings.TrimSpace(token)); err == nil {
				return fasthttp.RequestConfig{}
			}
		}
		if strings.HasPrefix(string(header.RequestURI()), "/api/webhooks/") {
			return fasthttp.RequestConfig{MaxRequestBodySize: maxWebhookBodyBytes}
		}
		return fasthttp.RequestConfig{MaxRequestBodySize: maxAnonymousBodyBytes}
	}
}
