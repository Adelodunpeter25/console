package fs

import (
	"bytes"
	"fmt"
	"image/png"
	"os"
	"strconv"
	"sync"

	"github.com/gen2brain/folio/pdf"
)

const maxPdfRenderCache = 16

var pdfRenderCache = struct {
	mu      sync.Mutex
	entries map[string][]byte
}{entries: make(map[string][]byte)}

// PdfPageCount returns the number of pages in a PDF.
func PdfPageCount(path string) (int, error) {
	doc, err := pdf.Open(path)
	if err != nil {
		return 0, err
	}
	defer doc.Close()
	return doc.NumPages(), nil
}

// RenderPdfPage renders one PDF page to PNG. Chat media cards use the cached
// bytes through the authenticated pdf-page endpoint instead of depending on
// the webview's native PDF plugin.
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

	info, infoErr := os.Stat(path)
	key := path + "|" + strconv.Itoa(page) + "|" + strconv.Itoa(dpi)
	if infoErr == nil {
		key += "|" + strconv.FormatInt(info.Size(), 10) + "|" + strconv.FormatInt(info.ModTime().UnixNano(), 10)
	}
	if cached, ok := pdfRenderCacheGet(key); ok {
		return append([]byte(nil), cached...), nil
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
	rendered := out.Bytes()
	pdfRenderCachePut(key, rendered)
	return append([]byte(nil), rendered...), nil
}

func pdfRenderCacheGet(key string) ([]byte, bool) {
	pdfRenderCache.mu.Lock()
	defer pdfRenderCache.mu.Unlock()
	data, ok := pdfRenderCache.entries[key]
	return data, ok
}

func pdfRenderCachePut(key string, data []byte) {
	pdfRenderCache.mu.Lock()
	defer pdfRenderCache.mu.Unlock()
	if len(pdfRenderCache.entries) >= maxPdfRenderCache {
		for old := range pdfRenderCache.entries {
			delete(pdfRenderCache.entries, old)
			break
		}
	}
	pdfRenderCache.entries[key] = append([]byte(nil), data...)
}
