package browser

import (
	"context"

	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/network"
	"github.com/chromedp/chromedp"
)

// Cookie is a browser cookie to inject into the server's Chromium profile.
type Cookie struct {
	Domain      string `json:"domain"`
	Path        string `json:"path"`
	Name        string `json:"name"`
	Value       string `json:"value"`
	ExpiresAtMs int64  `json:"expires_at_ms,omitempty"`
	Secure      bool   `json:"secure"`
	HTTPOnly    bool   `json:"http_only"`
}

// SetCookies injects cookies into the server's Chromium instance so they
// persist in its user-data-dir and are available to all agent browser tabs.
func (m *Manager) SetCookies(ctx context.Context, cookies []Cookie) error {
	if len(cookies) == 0 {
		return nil
	}
	chrome, release, err := m.useBrowser(ctx)
	if err != nil {
		return err
	}
	defer release()
	tabCtx, tabCancel := chromedp.NewContext(chrome.ctx)
	defer tabCancel()

	params := make([]*network.CookieParam, 0, len(cookies))
	for _, c := range cookies {
		if c.Name == "" || c.Domain == "" {
			continue
		}
		path := c.Path
		if path == "" {
			path = "/"
		}
		p := &network.CookieParam{
			Name:     c.Name,
			Value:    c.Value,
			Domain:   c.Domain,
			Path:     path,
			Secure:   c.Secure,
			HTTPOnly: c.HTTPOnly,
		}
		if c.ExpiresAtMs > 0 {
			p.Expires = cdp.TimeSinceEpoch(float64(c.ExpiresAtMs) / 1000.0)
		}
		params = append(params, p)
	}
	if len(params) == 0 {
		return nil
	}

	return runWithTimeout(ctx, func() error {
		return chromedp.Do(tabCtx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
			_, err := cdp.Call(c, t, network.SetCookies, network.SetCookiesParams{
				Cookies: params,
			})
			return err
		}))
	})
}
