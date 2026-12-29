package routes

import (
	"net/url"
	"sync"
	"time"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

var (
	htmlPreviewPath = "/api/fs/file/html"
	htmlTicketTTL   = time.Minute
)

type htmlTicket struct {
	path    string
	expires time.Time
}

var (
	htmlTicketsMu sync.Mutex
	htmlTickets   = map[string]htmlTicket{}
)

func htmlTicketURL(c fiber.Ctx) string {
	path := c.Query("path")
	id := utils.RandomID()
	now := time.Now()
	htmlTicketsMu.Lock()
	for k, t := range htmlTickets {
		if now.After(t.expires) {
			delete(htmlTickets, k)
		}
	}
	htmlTickets[id] = htmlTicket{path: path, expires: now.Add(htmlTicketTTL)}
	htmlTicketsMu.Unlock()
	q := url.Values{}
	q.Set("path", path)
	if theme := c.Query("theme"); theme != "" {
		q.Set("theme", theme)
	}
	// Card mode changes the served markup, so it must survive the ticket hop.
	if viewport := c.Query("viewport"); viewport != "" {
		q.Set("viewport", viewport)
	}
	q.Set("ticket", id)
	return htmlPreviewPath + "?" + q.Encode()
}

func redeemHTMLTicket(id, path string) bool {
	htmlTicketsMu.Lock()
	defer htmlTicketsMu.Unlock()
	t, ok := htmlTickets[id]
	delete(htmlTickets, id)
	return ok && t.path == path && time.Now().Before(t.expires)
}
