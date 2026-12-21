package fs

import (
	"bytes"
	"fmt"
	"image/png"

	"github.com/gen2brain/folio/pdf"
)

// RenderPdfPage renders one PDF page to PNG. It is used by the authenticated
// pdf-page endpoint so chat media cards do not depend on the webview's native
// PDF plugin.
func RenderPdfPage(path string, page, dpi int) ([]byte, error) {
	if page < 1 {
		return nil, fmt.Errorf("page must be at least 1")
	}
	if dpi < 72 {
		dpi = 72
	}
	if dpi > 150 {
		dpi = 150
	}
	doc, err := pdf.Open(path)
	if err != nil {
		return nil, err
	}
	defer doc.Close()
	if page > doc.NumPages() {
		return nil, fmt.Errorf("page %d is past the end of the document", page)
	}
	p, err := doc.Page(page - 1)
	if err != nil {
		return nil, err
	}
	img, err := p.ImageDPI(float64(dpi))
	if err != nil {
		return nil, err
	}
	var out bytes.Buffer
	if err := png.Encode(&out, img); err != nil {
		return nil, err
	}
	return out.Bytes(), nil
}
