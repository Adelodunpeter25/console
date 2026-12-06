//go:build !(linux || darwin)

package computer

import (
	"context"
	"errors"
)

// FrameHandler receives raw wire frames to stream to viewers.
type FrameHandler func(kind uint32, data []byte)

// ClipboardHandler receives UTF-8 text copied on the desktop.
type ClipboardHandler func(text string)

var errUnsupported = errors.New("computer: desktop streaming is not supported on this platform")

// Service is a stub: libvoxl ships for Linux and macOS only.
type Service struct{}

func New() *Service     { return &Service{} }
func Default() *Service { return &Service{} }
func (s *Service) Subscribe(context.Context, FrameHandler, ClipboardHandler) (func(), error) {
	return nil, errUnsupported
}
func (s *Service) SendMouse(int32, int32, uint32, int32) error { return errUnsupported }
func (s *Service) SendKey(uint32, bool) error                  { return errUnsupported }
func (s *Service) Resize(uint32, uint32) error                 { return errUnsupported }
func (s *Service) SetClipboard(string) error                   { return errUnsupported }
func (s *Service) ClipboardSupported() bool                    { return false }
func (s *Service) LastClipboard() (string, bool)               { return "", false }
func (s *Service) LastKeyFrame() []byte                        { return nil }
func HasClipboardLibrary() bool                                { return false }
func (s *Service) Close()                                      {}
