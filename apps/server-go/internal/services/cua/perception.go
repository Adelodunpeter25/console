// Capture identity, pixel diffing, and the coordinate gate for computer use.
//
// Two failures this exists to prevent, both seen in a real session:
//
//   - Clicking at coordinates guessed from window geometry, then "confirming"
//     the click worked because the PNG file grew by two bytes. Neither a
//     geometry guess nor a file size is evidence about what is on screen. So
//     every coordinate action must name a capture this runtime handed out, and
//     the only honest way to confirm a change is to compare pixels.
//   - Reinventing an image tool: with no comparison method available the model
//     wrote its own PNG decoder and hashed bytes. diff_captures answers that
//     question directly, so there is no reason to build one.
package cua

import (
	"bytes"
	"fmt"
	"image"
	"time"

	"github.com/MoeForge/moego/png"
)

// captureRingSize bounds remembered captures. A workable loop is observe →
// act → observe, so a handful is plenty; keeping every screenshot of a long
// session would pin tens of megabytes.
var captureRingSize = 8

// capture is one screenshot this runtime handed to a script, kept so a later
// action can name it and a later diff can compare against it.
type capture struct {
	id       string
	mime     string
	data     []byte
	pid      int64
	windowID int64
	at       time.Time
}

// describe renders the capture identity for a model-facing message.
func (c *capture) describe() string {
	if c == nil {
		return "none"
	}
	if c.windowID != 0 {
		return fmt.Sprintf("%s (window %d of pid %d)", c.id, c.windowID, c.pid)
	}
	return c.id
}

// captureStore is the per-session ring of captures, oldest first.
type captureStore struct {
	ring []*capture
	seq  int
}

// record stores a screenshot and returns its new identity. The id is minted
// here, not by the driver: the driver's snapshot_id identifies a tree read,
// which is a different thing from a picture and is absent on some methods.
func (s *captureStore) record(pid, windowID int64, mime string, data []byte) *capture {
	s.seq++
	c := &capture{
		id:       fmt.Sprintf("cap-%d", s.seq),
		mime:     mime,
		data:     data,
		pid:      pid,
		windowID: windowID,
		at:       time.Now(),
	}
	s.ring = append(s.ring, c)
	if len(s.ring) > captureRingSize {
		s.ring = s.ring[len(s.ring)-captureRingSize:]
	}
	return c
}

// get finds a remembered capture by id.
func (s *captureStore) get(id string) (*capture, bool) {
	for i := len(s.ring) - 1; i >= 0; i-- {
		if s.ring[i].id == id {
			return s.ring[i], true
		}
	}
	return nil, false
}

// latest is the most recent capture, or nil before the first one.
func (s *captureStore) latest() *capture {
	if len(s.ring) == 0 {
		return nil
	}
	return s.ring[len(s.ring)-1]
}

// ids lists what a script could name, for an error that does not leave the
// model guessing.
func (s *captureStore) ids() []string {
	out := make([]string, 0, len(s.ring))
	for _, c := range s.ring {
		out = append(out, c.id)
	}
	return out
}

// diffResult is one before/after comparison. Box is the bounding rectangle of
// the change in the before capture's coordinates, nil when nothing moved; a
// model can pass those numbers straight to click.
type diffResult struct {
	Before         string   `json:"before"`
	After          string   `json:"after"`
	Width          int      `json:"width"`
	Height         int      `json:"height"`
	ChangedPixels  int      `json:"changedPixels"`
	ChangedPercent float64  `json:"changedPercent"`
	Identical      bool     `json:"identical"`
	Box            *diffBox `json:"changedBox,omitempty"`
	Note           string   `json:"note,omitempty"`
}

// diffBox is a changed region in pixel coordinates, inclusive of Min and
// exclusive of Max (half-open, the usual image-rect convention).
type diffBox struct {
	X      int `json:"x"`
	Y      int `json:"y"`
	Width  int `json:"width"`
	Height int `json:"height"`
}

// diffCaptures compares two captures pixel by pixel.
//
// A differing size is an error rather than a comparison: it means the two
// pictures are of different things (a resize, a different window, a different
// display), and reporting some cropped overlap as "N pixels changed" would be
// a fabricated number.
func diffCaptures(before, after *capture) (diffResult, error) {
	beforeImg, err := decodeCapture(before)
	if err != nil {
		return diffResult{}, fmt.Errorf("could not decode %s: %w", before.describe(), err)
	}
	afterImg, err := decodeCapture(after)
	if err != nil {
		return diffResult{}, fmt.Errorf("could not decode %s: %w", after.describe(), err)
	}
	b := beforeImg.Bounds()
	a := afterImg.Bounds()
	if b.Dx() != a.Dx() || b.Dy() != a.Dy() {
		return diffResult{}, fmt.Errorf(
			"cannot compare %s (%dx%d) with %s (%dx%d): the pictures have different sizes, so they are not the same target. Capture the same window again with the same size, then diff.",
			before.id, b.Dx(), b.Dy(), after.id, a.Dx(), a.Dy())
	}

	width, height := b.Dx(), b.Dy()
	minX, minY, maxX, maxY := width, height, -1, -1
	changed := 0
	for y := 0; y < height; y++ {
		for x := 0; x < width; x++ {
			if samePixel(beforeImg, afterImg, b.Min.X+x, b.Min.Y+y, a.Min.X+x, a.Min.Y+y) {
				continue
			}
			changed++
			if x < minX {
				minX = x
			}
			if y < minY {
				minY = y
			}
			if x > maxX {
				maxX = x
			}
			if y > maxY {
				maxY = y
			}
		}
	}

	result := diffResult{
		Before:         before.id,
		After:          after.id,
		Width:          width,
		Height:         height,
		ChangedPixels:  changed,
		ChangedPercent: float64(changed) / float64(width*height) * 100,
		Identical:      changed == 0,
	}
	if changed > 0 {
		result.Box = &diffBox{X: minX, Y: minY, Width: maxX - minX + 1, Height: maxY - minY + 1}
		return result, nil
	}
	result.Note = "the pictures are pixel-identical, so nothing on screen changed between them. An action you took between these two captures had no visible effect: do not report it as success."
	return result, nil
}

// samePixel compares two pixels by their 16-bit premultiplied RGBA values.
// Exact equality is deliberate: a screenshot of an unchanged screen is
// byte-identical in practice, and any tolerance would let a small but real
// change (a caret, a checkbox, a disabled button) disappear into rounding.
func samePixel(x, y image.Image, x1, y1, x2, y2 int) bool {
	r1, g1, b1, a1 := x.At(x1, y1).RGBA()
	r2, g2, b2, a2 := y.At(x2, y2).RGBA()
	return r1 == r2 && g1 == g2 && b1 == b2 && a1 == a2
}

// decodeCapture turns a stored capture into an image. PNG is the driver's
// format; anything else is reported rather than guessed at.
func decodeCapture(c *capture) (image.Image, error) {
	if c == nil || len(c.data) == 0 {
		return nil, fmt.Errorf("the capture carried no image data")
	}
	if c.mime != "" && c.mime != "image/png" {
		return nil, fmt.Errorf("unsupported capture format %q; only png can be compared", c.mime)
	}
	img, err := png.Decode(bytes.NewReader(c.data))
	if err != nil {
		return nil, err
	}
	return img, nil
}
