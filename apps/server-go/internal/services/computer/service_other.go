//go:build !(linux || darwin)

package computer

import (
	"context"
	"errors"
)

var errUnsupported = errors.New("computer: desktop streaming is not supported on this platform")

// Service is a stub: libvoxl ships for Linux and macOS only.
type Service struct{}

func New() *Service     { return &Service{} }
func Default() *Service { return &Service{} }
func (s *Service) Subscribe(context.Context, bool) (*Viewer, error) {
	return nil, errUnsupported
}
func (s *Service) Close()    {}
func (v *Viewer) Send(Input) {}
func (v *Viewer) Close()     {}
func RunCapture() error      { return errUnsupported }
