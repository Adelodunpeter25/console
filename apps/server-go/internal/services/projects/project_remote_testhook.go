package projects

// ExpireRemoteCacheForTest drops every cached origin, as if the cache window
// had passed. Tests in another package cannot move the clock, so they call this.
func ExpireRemoteCacheForTest() {
	remoteMu.Lock()
	defer remoteMu.Unlock()
	remoteCache = map[string]cachedRemote{}
}
