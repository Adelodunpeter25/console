package fs

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"image"
	"image/color"
	"image/draw"
	"image/jpeg"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"sync"
	"time"

	"github.com/gen2brain/folio/pdf"
	"golang.org/x/sync/singleflight"
)

const (
	pdfPageJPEGQuality   = 85
	pdfPageCacheMaxBytes = 256 << 20
	pdfPagePruneEvery    = 32
)

var (
	pdfPageFlight singleflight.Group
	pdfPagePrune  struct {
		sync.Mutex
		writes int
	}
	pdfPageDirOnce sync.Once
	pdfPageDir     string
)

// PdfPageCount returns the number of pages in a PDF.
func PdfPageCount(path string) (int, error) {
	doc, err := pdf.Open(path)
	if err != nil {
		return 0, err
	}
	defer doc.Close()
	return doc.NumPages(), nil
}

func clampPdfDPI(dpi int) int {
	return min(max(dpi, 72), 150)
}

// PdfPageETag identifies one rendered page of the file as it is on disk now,
// so the pdf-page route can answer 304 from a stat without rendering.
func PdfPageETag(path string, page, dpi int) (string, error) {
	info, err := os.Stat(path)
	if err != nil {
		return "", err
	}
	return `"` + pdfPageKey(path, info, page, clampPdfDPI(dpi)) + `"`, nil
}

func pdfPageKey(path string, info os.FileInfo, page, dpi int) string {
	sum := sha256.Sum256([]byte(path + "|" + strconv.FormatInt(info.Size(), 10) + "|" +
		strconv.FormatInt(info.ModTime().UnixNano(), 10) + "|" + strconv.Itoa(page) + "|" + strconv.Itoa(dpi)))
	return hex.EncodeToString(sum[:16])
}

// RenderPdfPage renders one PDF page to JPEG. Rendered pages are kept on disk
// per file version, and concurrent requests for the same page share one
// render, so chat media cards only pay for a page once.
func RenderPdfPage(path string, page, dpi int) ([]byte, error) {
	if page < 1 {
		return nil, fmt.Errorf("page must be at least 1")
	}
	dpi = clampPdfDPI(dpi)
	info, err := os.Stat(path)
	if err != nil {
		return nil, err
	}
	key := pdfPageKey(path, info, page, dpi)
	dir := pdfPageCacheDir()
	cached := ""
	if dir != "" {
		cached = filepath.Join(dir, key+".jpg")
		if data, err := os.ReadFile(cached); err == nil {
			now := time.Now()
			_ = os.Chtimes(cached, now, now)
			return data, nil
		}
	}
	v, err, _ := pdfPageFlight.Do(key, func() (any, error) {
		data, err := renderPdfPageJPEG(path, page, dpi)
		if err != nil {
			return nil, err
		}
		if cached != "" {
			storePdfPage(dir, cached, data)
		}
		return data, nil
	})
	if err != nil {
		return nil, err
	}
	return v.([]byte), nil
}

func renderPdfPageJPEG(path string, page, dpi int) ([]byte, error) {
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
	// JPEG has no alpha; flatten onto white so transparent areas stay white.
	flat := image.NewRGBA(img.Bounds())
	draw.Draw(flat, flat.Bounds(), &image.Uniform{C: color.White}, image.Point{}, draw.Src)
	draw.Draw(flat, flat.Bounds(), img, img.Bounds().Min, draw.Over)
	var out bytes.Buffer
	if err := jpeg.Encode(&out, flat, &jpeg.Options{Quality: pdfPageJPEGQuality}); err != nil {
		return nil, err
	}
	return out.Bytes(), nil
}

func pdfPageCacheDir() string {
	pdfPageDirOnce.Do(func() {
		base, err := os.UserCacheDir()
		if err != nil || base == "" {
			base = os.TempDir()
		}
		dir := filepath.Join(base, "console", "pdf-pages")
		if os.MkdirAll(dir, 0o700) == nil {
			pdfPageDir = dir
		}
	})
	return pdfPageDir
}

func storePdfPage(dir, dest string, data []byte) {
	tmp, err := os.CreateTemp(dir, ".page-*")
	if err != nil {
		return
	}
	_, werr := tmp.Write(data)
	cerr := tmp.Close()
	if werr != nil || cerr != nil || os.Rename(tmp.Name(), dest) != nil {
		_ = os.Remove(tmp.Name())
		return
	}
	pdfPagePrune.Lock()
	pdfPagePrune.writes++
	due := pdfPagePrune.writes%pdfPagePruneEvery == 1
	pdfPagePrune.Unlock()
	if due {
		go prunePdfPages(dir)
	}
}

// prunePdfPages drops the least recently used pages once the cache passes its
// size cap, down to three quarters of it.
func prunePdfPages(dir string) {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return
	}
	type page struct {
		path string
		size int64
		mod  time.Time
	}
	var pages []page
	var total int64
	for _, e := range entries {
		if e.IsDir() || filepath.Ext(e.Name()) != ".jpg" {
			continue
		}
		info, err := e.Info()
		if err != nil {
			continue
		}
		pages = append(pages, page{filepath.Join(dir, e.Name()), info.Size(), info.ModTime()})
		total += info.Size()
	}
	if total <= pdfPageCacheMaxBytes {
		return
	}
	sort.Slice(pages, func(i, j int) bool { return pages[i].mod.Before(pages[j].mod) })
	for _, p := range pages {
		if total <= pdfPageCacheMaxBytes*3/4 {
			break
		}
		if os.Remove(p.path) == nil {
			total -= p.size
		}
	}
}
