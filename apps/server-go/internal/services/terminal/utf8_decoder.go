package terminal

import (
	"strings"
	"unicode/utf8"
)

// utf8Decoder joins partial multibyte sequences split across pipe chunks,
// matching Bun's TextDecoder({stream:true}) behavior.
type utf8Decoder struct {
	pending []byte
}

func newUTF8Decoder() *utf8Decoder {
	return &utf8Decoder{}
}

// UTF8Decoder is the exported streaming decoder shared by the PTY terminal
// path (JSON mode) and bash capture. It buffers a trailing partial rune
// across chunks so multibyte characters split across reads survive.
type UTF8Decoder = utf8Decoder

// NewUTF8Decoder creates a streaming UTF-8 decoder.
func NewUTF8Decoder() *UTF8Decoder {
	return newUTF8Decoder()
}

// Decode decodes chunk, holding back a trailing partial rune for the next
// call. Invalid bytes become U+FFFD, as TextDecoder does.
func (d *UTF8Decoder) Decode(chunk []byte) string {
	return d.decode(chunk)
}

// Flush emits a replacement for a rune that was still incomplete at EOF.
func (d *UTF8Decoder) Flush() string {
	if len(d.pending) == 0 {
		return ""
	}
	d.pending = nil
	return string(utf8.RuneError)
}

func (d *utf8Decoder) decode(chunk []byte) string {
	data := append(d.pending, chunk...)
	d.pending = nil
	var out strings.Builder
	out.Grow(len(data))
	for len(data) > 0 {
		r, size := utf8.DecodeRune(data)
		if r != utf8.RuneError || size > 1 {
			out.Write(data[:size])
			data = data[size:]
			continue
		}
		n := validUTF8PrefixLen(data)
		if n == len(data) {
			d.pending = append(d.pending, data...)
			break
		}
		if n == 0 {
			n = 1
		}
		out.WriteRune(utf8.RuneError)
		data = data[n:]
	}
	return out.String()
}

// validUTF8PrefixLen returns the length of data's valid (possibly incomplete)
// rune prefix. Padding a candidate with continuation bytes lets DecodeRune
// decide without hand-rolling the UTF-8 continuation ranges.
func validUTF8PrefixLen(data []byte) int {
	for n := min(len(data), utf8.UTFMax); n > 0; n-- {
		padded := make([]byte, utf8.UTFMax)
		copy(padded, data[:n])
		for i := n; i < len(padded); i++ {
			padded[i] = 0x80
		}
		if r, _ := utf8.DecodeRune(padded); r != utf8.RuneError {
			return n
		}
	}
	return 0
}
