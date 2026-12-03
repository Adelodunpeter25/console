// The key that joins one repository across servers.
package projects

import (
	"net/url"
	"path/filepath"
	"strings"
)

// ProjectKey names a project so the same repository on two servers groups as
// one. A project with an origin remote is keyed by that remote ("remote:" plus
// host and path, scheme, credentials and ".git" stripped, GitHub paths
// lowercased because GitHub ignores case). One without a remote is keyed by its
// own server and folder, which can never equal another server's key, so a repo
// with no remote is never merged by accident.
func ProjectKey(remoteURL, serverID, dir string) string {
	if host, path, ok := parseRemote(remoteURL); ok {
		if isGitHub(host) {
			path = strings.ToLower(path)
		}
		return "remote:" + host + "/" + path
	}
	return "host:" + serverID + ":" + filepath.Clean(dir)
}

func isGitHub(host string) bool {
	h := strings.ToLower(host)
	return h == "github.com" || strings.HasSuffix(h, ".github.com")
}

// parseRemote accepts https://, http://, ssh://, git:// and scp-like
// (git@host:owner/repo) remotes. The port is kept in the host so two services
// on one machine stay apart.
func parseRemote(raw string) (host, path string, ok bool) {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return "", "", false
	}
	if strings.Contains(raw, "://") {
		u, err := url.Parse(raw)
		if err != nil || u.Host == "" {
			return "", "", false
		}
		host = strings.ToLower(u.Host)
		path = u.Path
	} else if at := strings.Index(raw, "@"); at >= 0 && strings.Contains(raw[at:], ":") {
		rest := raw[at+1:]
		colon := strings.Index(rest, ":")
		host = strings.ToLower(rest[:colon])
		path = rest[colon+1:]
	} else {
		return "", "", false
	}
	// Credentials never belong in the key.
	if i := strings.LastIndex(host, "@"); i >= 0 {
		host = host[i+1:]
	}
	path = strings.Trim(path, "/")
	path = strings.TrimSuffix(path, ".git")
	path = strings.Trim(path, "/")
	if host == "" || path == "" {
		return "", "", false
	}
	return host, path, true
}
