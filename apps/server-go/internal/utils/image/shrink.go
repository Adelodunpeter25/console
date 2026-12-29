package imageutil

import (
	"bytes"
	"image"
	"image/png"
)

// Shrunk is a screenshot ready to send, and the size it had.
type Shrunk struct {
	Payload
	FromWidth, FromHeight int
}

// Shrink scales an image down so its longest side is at most edge, and returns
// it as PNG or JPEG, whichever takes fewer bytes. An image it cannot decode
// comes back unchanged.
func Shrink(data []byte, mime string, edge int) Shrunk {
	out := Shrunk{Payload: Payload{Mime: mime, Data: data}}
	img, _, err := image.Decode(bytes.NewReader(data))
	if err != nil {
		return out
	}
	w, h := img.Bounds().Dx(), img.Bounds().Dy()
	out.Width, out.Height, out.FromWidth, out.FromHeight = w, h, w, h
	if long := max(w, h); long > edge {
		out.Width, out.Height, out.Resized = max(1, w*edge/long), max(1, h*edge/long), true
		img = scaleImage(img, out.Width, out.Height)
		out.Data = nil
		var buf bytes.Buffer
		// encodePNG's best compression takes several times as long.
		if png.Encode(&buf, img) == nil {
			out.Data, out.Mime = buf.Bytes(), "image/png"
		}
	}
	if jpg, err := encodeJPEG(img); err == nil && (out.Data == nil || len(jpg) < len(out.Data)) {
		out.Data, out.Mime = jpg, "image/jpeg"
	}
	if out.Data == nil {
		return Shrunk{Payload: Payload{Mime: mime, Data: data, Width: w, Height: h}, FromWidth: w, FromHeight: h}
	}
	return out
}
