package remote

import (
	"slices"
	"strings"
)

// Tools can run on another server. Every other tool belongs to the chat, such
// as asking the user, and stays with it wherever its other calls go.
var Tools = []string{
	"bash", "bashJob", "readFile", "writeFile", "editFile", "batchWrite", "glob", "grep", "listDir", "viewMedia",
	"serverSync", "serverChanges", "serverPull",
	"browser", "browserReset", "computer", "computerReset", "sim", "simReset",
	"webFetch", "webSearch", "github", "githubReset", "mcp",
	// Shown here, from a file or a port there.
	"showMedia", "render", "preview", "serverPort",
	// Runs here, but starts out working there.
	"subagent",
}

// Runs reports whether a call can run on another server.
func Runs(tool, method string) bool {
	if tool == "console" {
		return strings.HasPrefix(method, "port.") || strings.HasPrefix(method, "ports.")
	}
	return slices.Contains(Tools, tool)
}
