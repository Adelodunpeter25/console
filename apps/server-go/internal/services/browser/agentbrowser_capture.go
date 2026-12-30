package browser

// Agent Browser capture and emulation: screenshots (incl. pixel clips via
// chromedp), PDF export, and per-tab emulate (viewport/device/media/geo/
// offline/headers/credentials).

import (
	"context"
	"fmt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/MoeForge/moego/base64"
	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/page"
	"github.com/chromedp/chromedp"
	"os"
	"strconv"
	"strings"
)

func (m *Manager) abEmulate(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return abFailResult(e, err), nil
	}
	applied := []string{}
	run := func(args ...string) error {
		_, err := m.abDo(ctx, e, args...)
		return err
	}
	if req.ViewportW > 0 && req.ViewportH > 0 {
		args := []string{"set", "viewport", strconv.Itoa(req.ViewportW), strconv.Itoa(req.ViewportH)}
		if req.ViewportScale > 0 {
			args = append(args, strconv.FormatFloat(req.ViewportScale, 'f', -1, 64))
		}
		if err := run(args...); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, fmt.Sprintf("viewport %dx%d", req.ViewportW, req.ViewportH))
	}
	if req.Device != "" {
		if err := run("set", "device", req.Device); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "device "+req.Device)
	}
	if req.Media != "" {
		args := []string{"set", "media"}
		for _, part := range strings.Split(req.Media, ",") {
			args = append(args, strings.TrimSpace(part))
		}
		if err := run(args...); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "media "+req.Media)
	}
	if req.HasGeo {
		if err := run("set", "geo", strconv.FormatFloat(req.GeoLat, 'f', -1, 64), strconv.FormatFloat(req.GeoLng, 'f', -1, 64)); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "geo")
	}
	if req.Offline != nil {
		state := "off"
		if *req.Offline {
			state = "on"
		}
		if err := run("set", "offline", state); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "offline "+state)
	}
	if req.Headers != "" {
		if err := run("set", "headers", req.Headers); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "headers")
	}
	if req.CredsUser != "" || req.CredsPass != "" {
		if err := run("set", "credentials", req.CredsUser, req.CredsPass); err != nil {
			return abFailResult(e, err), nil
		}
		applied = append(applied, "basic-auth credentials (not echoed)")
	}
	if len(applied) == 0 {
		return tools.BrowserActionResult{Error: "[tab " + e.id + "] emulate needs at least one of viewport, device, media, geo, offline, headers or credentials"}, nil
	}
	url, title := m.refreshTabMeta(e)
	return tools.BrowserActionResult{Result: formatTabHeader(e.id, title, url) + "\n\nEmulated: " + strings.Join(applied, ", ") + "."}, nil
}

func (m *Manager) abPdf(ctx context.Context, e *tabEntry) (tools.BrowserActionResult, error) {
	f, err := os.CreateTemp("", "console-ab-pdf-*.pdf")
	if err != nil {
		return abFailResult(e, err), nil
	}
	path := f.Name()
	_ = f.Close()
	defer os.Remove(path)
	if _, err := m.abDo(ctx, e, "pdf", path); err != nil {
		return abFailResult(e, err), nil
	}
	data, err := os.ReadFile(path)
	if err != nil {
		return abFailResult(e, err), nil
	}
	url, title := m.refreshTabMeta(e)
	return tools.BrowserActionResult{
		Result:      formatTabHeader(e.id, title, url) + "\n\nPDF attached (" + strconv.Itoa(len(data)) + " bytes).",
		ImageBase64: base64.StdEncoding.EncodeToString(data), ImageMime: "application/pdf",
	}, nil
}

func (m *Manager) abScreenshot(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return abFailResult(e, err), nil
	}
	f, err := os.CreateTemp("", "console-ab-shot-*.png")
	if err != nil {
		return abFailResult(e, err), nil
	}
	path := f.Name()
	_ = f.Close()
	defer os.Remove(path)
	args := []string{"screenshot"}
	if req.FullPage {
		args = append(args, "--full")
	}
	if req.Annotate && req.ShotSelector == "" && req.Clip == nil {
		args = append(args, "--annotate")
	}
	if req.IfChanged {
		args = append(args, "--if-changed")
	}
	if req.ShotSelector != "" && req.Clip == nil {
		args = append(args, req.ShotSelector)
	}
	args = append(args, path)
	out, err := m.abRun(ctx, e, args...)
	if err != nil {
		return abFailResult(e, err), nil
	}
	if req.IfChanged && (strings.Contains(out, "unchanged") || strings.Contains(out, "no change")) {
		url, title := m.refreshTabMeta(e)
		return tools.BrowserActionResult{Result: formatTabHeader(e.id, title, url) + "\n\nScreenshot unchanged since the last capture."}, nil
	}
	data, err := os.ReadFile(path)
	if err != nil || len(data) == 0 {
		return abFailResult(e, fmt.Errorf("screenshot produced no image")), nil
	}
	legend := ""
	if req.Annotate {
		if i := strings.Index(out, "[1]"); i >= 0 {
			legend = "\n" + strings.TrimSpace(out[i:])
		}
	}
	url, title := m.refreshTabMeta(e)
	return tools.BrowserActionResult{
		Result:      formatTabHeader(e.id, title, url) + "\n\nScreenshot attached." + legend,
		ImageBase64: base64.StdEncoding.EncodeToString(data), ImageMime: "image/png",
	}, nil
}

// abLocate resolves a locator to the driver-shaped locate JSON the kernel
// reads (label/disabled/rect/clamped). Disabled comes from a read-only
// eval; the rect from Agent Browser get box on plain targets, or the
// stamped geometry for semantic locators.

func clipScreenshot(c context.Context, t *chromedp.Target, clip *tools.BrowserClip) ([]byte, error) {
	res, err := cdp.Call(c, t, page.CaptureScreenshot, page.CaptureScreenshotParams{
		Clip: &page.Viewport{X: clip.X, Y: clip.Y, Width: clip.Width, Height: clip.Height, Scale: 1},
	})
	if err != nil {
		return nil, err
	}
	return res.Data, nil
}
