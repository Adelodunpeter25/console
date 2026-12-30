// Wire types for browser actions: the request and result the server's
// headless browser answers. The `browser` tool that drives them lives in
// internal/services/browseruse (the JS kernel); the driver itself lives in
// internal/services/browser.
package tools

import "context"

// BrowserActionRequest is one low-level page action the browser manager runs.
type BrowserActionRequest struct {
	Action   string `json:"action"`
	URL      string `json:"url,omitempty"`
	Script   string `json:"script,omitempty"`
	Selector string `json:"selector,omitempty"`
	TabID    string `json:"tabId,omitempty"`
	// wait_for conditions (all provided conditions must hold).
	URLContains string `json:"urlContains,omitempty"`
	Text        string `json:"text,omitempty"`
	TimeoutMs   int    `json:"timeoutMs,omitempty"`
	// Element refs from 'snapshot', used by click/type.
	Ref    string `json:"ref,omitempty"`
	Submit bool   `json:"submit,omitempty"`
	// NewTab forces navigate to open a fresh tab instead of reusing one
	// already on the URL. The kernel's browser.open uses it so the tab it
	// opens is unambiguously its own, and reset closes only those.
	NewTab bool `json:"newTab,omitempty"`
	// AcceptDialog answers OK to the one confirm or prompt this click/type
	// opens. Without it they are dismissed.
	AcceptDialog bool `json:"acceptDialog,omitempty"`
	// network/console reads: only entries with Seq greater than Since are
	// returned, so a cursor from an earlier read resumes where it left off.
	Since           int64  `json:"since,omitempty"`
	WaitNetworkIdle bool   `json:"waitNetworkIdle,omitempty"`
	WaitStable      bool   `json:"waitStable,omitempty"`
	WaitResponse    string `json:"waitResponse,omitempty"`
	Status          int    `json:"status,omitempty"`
	Level           string `json:"level,omitempty"`
	Limit           int    `json:"limit,omitempty"`
	FullPage        bool   `json:"fullPage,omitempty"`
	// Pointer and keyboard input. X/Y are viewport pixels and stand in for a
	// Ref/Selector target; the To* fields are the drag destination.
	X          *float64 `json:"x,omitempty"`
	Y          *float64 `json:"y,omitempty"`
	ToX        *float64 `json:"toX,omitempty"`
	ToY        *float64 `json:"toY,omitempty"`
	ToRef      string   `json:"toRef,omitempty"`
	ToSelector string   `json:"toSelector,omitempty"`
	Key        string   `json:"key,omitempty"`
	// Clip restricts a screenshot to a viewport region in CSS pixels.
	Clip *BrowserClip `json:"clip,omitempty"`
	// Snapshot rendering options (Agent Browser snapshot flags). Depth 0 = unlimited.
	Compact bool `json:"compact,omitempty"`
	URLs    bool `json:"urls,omitempty"`
	Depth   int  `json:"depth,omitempty"`
	Delta   bool `json:"delta,omitempty"`
	Full    bool `json:"full,omitempty"`
	// Screenshot extras.
	Annotate  bool `json:"annotate,omitempty"`
	IfChanged bool `json:"ifChanged,omitempty"`
	// Element screenshots go through Agent Browser with this selector/ref
	// instead of a chromedp clip; Clip stays for pixel regions.
	ShotSelector string `json:"shotSelector,omitempty"`
	// emulate: viewport/device/media/geo/offline/headers/credentials.
	ViewportW     int     `json:"viewportW,omitempty"`
	ViewportH     int     `json:"viewportH,omitempty"`
	ViewportScale float64 `json:"viewportScale,omitempty"`
	Device        string  `json:"device,omitempty"`
	Media         string  `json:"media,omitempty"` // dark|light|reduced-motion, comma-joined
	GeoLat        float64 `json:"geoLat,omitempty"`
	GeoLng        float64 `json:"geoLng,omitempty"`
	HasGeo        bool    `json:"hasGeo,omitempty"`
	Offline       *bool   `json:"offline,omitempty"`
	Headers       string  `json:"headers,omitempty"`
	// upload: server-local file paths for the file input.
	CredsUser string   `json:"credsUser,omitempty"`
	CredsPass string   `json:"credsPass,omitempty"`
	Files     []string `json:"files,omitempty"`
}

// BrowserClip is a screenshot region.
type BrowserClip struct {
	X      float64 `json:"x"`
	Y      float64 `json:"y"`
	Width  float64 `json:"width"`
	Height float64 `json:"height"`
}

// BrowserActionResult is the outcome of one low-level page action.
type BrowserActionResult struct {
	Result string `json:"result,omitempty"`
	Error  string `json:"error,omitempty"`
	// ImageBase64 is an optional picture (screenshot action) in the ImageMime
	// format.
	ImageBase64 string `json:"imageBase64,omitempty"`
	ImageMime   string `json:"imageMime,omitempty"`
	// Status is the HTTP status of the page a navigate loaded; 0 when the
	// page did not come over HTTP.
	Status int `json:"status,omitempty"`
	// Notes report things the caller did not ask about but must know, such
	// as a dialog that was answered for it.
	Notes []string `json:"notes,omitempty"`
}

// BrowserHandler runs one low-level browser action.
type BrowserHandler func(ctx context.Context, req BrowserActionRequest) (BrowserActionResult, error)
