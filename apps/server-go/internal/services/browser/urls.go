package browser

import (
	"fmt"
	"net"
	"net/url"
	"strings"
)

// navigableURL returns the URL the browser may open. It is an allowlist: the
// browser runs on the server, so file: and chrome: pages would let a page
// that tricks the agent read the server's own files and browser state.
func navigableURL(raw string) (string, error) {
	raw = strings.TrimSpace(raw)
	lower := strings.ToLower(raw)
	if lower == "about:blank" || strings.HasPrefix(lower, "data:") {
		return raw, nil
	}
	if !strings.Contains(raw, "://") {
		scheme, rest, hasColon := strings.Cut(raw, ":")
		if hasColon && !strings.ContainsAny(scheme, "/?#") && (rest == "" || rest[0] < '0' || rest[0] > '9') {
			return "", schemeError(scheme)
		}
		host := scheme
		if i := strings.IndexAny(host, "/?#"); i >= 0 {
			host = host[:i]
		}
		if host == "" {
			return "", fmt.Errorf("%q is not a web address", raw)
		}
		if strings.EqualFold(host, "localhost") || net.ParseIP(host) != nil {
			raw = "http://" + raw
		} else {
			raw = "https://" + raw
		}
	}
	u, err := url.Parse(raw)
	if err != nil {
		return "", fmt.Errorf("invalid URL: %w", err)
	}
	if s := strings.ToLower(u.Scheme); s != "http" && s != "https" {
		return "", schemeError(u.Scheme)
	}
	if u.Host == "" {
		return "", fmt.Errorf("%q has no host", raw)
	}
	return raw, nil
}

func schemeError(scheme string) error {
	return fmt.Errorf("the browser only opens http and https pages, not %s: addresses", scheme)
}
