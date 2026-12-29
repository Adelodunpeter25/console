package auth

// IrohScheme marks a server address whose host is an iroh node ID.
const IrohScheme = "console-iroh"

// IrohBaseURL is the base URL for a server reachable at an iroh node ID.
func IrohBaseURL(nodeID string) string { return IrohScheme + "://" + nodeID }
