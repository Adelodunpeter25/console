package bench

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
)

// FixtureServer serves the deterministic local site used by browser bench
// tasks. Pages have stable data and a delayed element; no captchas or network
// calls, so results are repeatable across runs.
type FixtureServer struct {
	server *httptest.Server
	URL    string
}

// StartFixtureServer starts the fixture site on a loopback port.
func StartFixtureServer() (*FixtureServer, error) {
	mux := http.NewServeMux()
	mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/":
			w.Header().Set("Content-Type", "text/html; charset=utf-8")
			fmt.Fprint(w, fixtureHome)
		case "/page2":
			w.Header().Set("Content-Type", "text/html; charset=utf-8")
			fmt.Fprint(w, fixturePage2)
		case "/delayed":
			w.Header().Set("Content-Type", "text/html; charset=utf-8")
			fmt.Fprint(w, fixtureDelayed)
		default:
			http.NotFound(w, r)
		}
	})
	srv := httptest.NewServer(mux)
	return &FixtureServer{server: srv, URL: srv.URL}, nil
}

// Close stops the fixture server.
func (f *FixtureServer) Close() { f.server.Close() }

const fixtureHome = `<!doctype html>
<html><head><title>Bench Fixture</title></head><body>
<h1>Bench Fixture</h1>
<form action="/search"><input id="q" name="q" placeholder="Search"><button type="submit">Go</button></form>
<table id="results">
<thead><tr><th>Name</th><th>Price</th><th>Code</th></tr></thead>
<tbody>
<tr class="item"><td>Widget</td><td class="price">$12.50</td><td class="code">W-100</td></tr>
<tr class="item"><td>Gadget</td><td class="price">$25.00</td><td class="code">G-200</td></tr>
<tr class="item"><td>Doohickey</td><td class="price">$7.25</td><td class="code">D-300</td></tr>
</tbody></table>
<a id="next" href="/page2">Next page</a>
<button id="reveal">Reveal</button>
<div id="secret" style="display:none">SECRET-TOKEN-42</div>
<script>document.getElementById("reveal").addEventListener("click", function(){document.getElementById("secret").style.display="block";});</script>
</body></html>`

const fixturePage2 = `<!doctype html>
<html><head><title>Bench Fixture - Page 2</title></head><body>
<h1>Page 2</h1>
<table id="results"><tbody>
<tr class="item"><td>Thing</td><td class="price">$9.99</td><td class="code">T-400</td></tr>
<tr class="item"><td>Other</td><td class="price">$3.50</td><td class="code">O-500</td></tr>
</tbody></table>
<a id="prev" href="/">Previous page</a>
</body></html>`

const fixtureDelayed = `<!doctype html>
<html><head><title>Bench Fixture - Delayed</title></head><body>
<h1>Delayed content</h1>
<p id="status">waiting</p>
<script>
setTimeout(function () {
  document.getElementById('status').textContent = 'READY-7788';
}, 1200);
</script>
</body></html>`

// shellQuote quotes a value for safe interpolation into a bash -c command.
func shellQuote(s string) string {
	return "'" + strings.ReplaceAll(s, "'", `'''`) + "'"
}
