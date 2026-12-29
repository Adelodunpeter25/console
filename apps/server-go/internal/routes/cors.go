// CORS for the web client, which runs on another origin than the server.
package routes

import (
	"log/slog"
	"net/url"
	"os"
	"strings"

	"github.com/gofiber/fiber/v3"
	"github.com/gofiber/fiber/v3/middleware/cors"
)

// webOriginsEnv optionally limits which sites may call the API from a browser,
// comma separated, e.g. "https://console.pages.dev,http://localhost:5173".
// Unset allows any site: every route needs a bearer token and none uses
// cookies, so a page on another origin has no credential to borrow.
const webOriginsEnv = "CONSOLE_WEB_ORIGINS"

func webOrigins() []string {
	var origins []string
	for _, raw := range strings.Split(os.Getenv(webOriginsEnv), ",") {
		origin := strings.TrimRight(strings.TrimSpace(raw), "/")
		if origin == "" {
			continue
		}
		if origin != "*" {
			u, err := url.Parse(origin)
			if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" || u.Path != "" {
				slog.Warn("ignoring web origin that is not scheme://host[:port]", "origin", raw)
				continue
			}
		}
		origins = append(origins, origin)
	}
	return origins
}

// corsMiddleware answers browser preflights and marks responses for the
// allowed origins.
func corsMiddleware() fiber.Handler {
	origins := webOrigins()
	if len(origins) == 0 {
		origins = []string{"*"}
	}
	return cors.New(cors.Config{
		AllowOrigins:  origins,
		AllowHeaders:  []string{"Authorization", "Content-Type", "Accept", pingHeader, textOnceHeader},
		ExposeHeaders: []string{pingHeader},
		MaxAge:        600,
		// A public page reaching a server on a private address asks for this.
		AllowPrivateNetwork: true,
	})
}
