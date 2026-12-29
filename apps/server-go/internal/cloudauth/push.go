package cloudauth

import (
	"context"
	"errors"
)

// ErrDeviceGone means the account no longer has a phone to push to.
var ErrDeviceGone = errors.New("device gone")

// Push hands the control plane an encrypted notification for one device.
func (s *Service) Push(ctx context.Context, deviceID, box string, silent bool) error {
	cred := s.Credential()
	if cred == nil || cred.AccountID == "" {
		return errors.New("not signed in to a Console account")
	}
	err := newClient(cred.API).do(ctx, "POST", "/v1/servers/push", cred.AccountID+"."+cred.ServerID+"."+cred.Secret,
		map[string]any{"device_id": deviceID, "box": box, "silent": silent}, nil)
	var ae *apiError
	if errors.As(err, &ae) && ae.Status == 404 && ae.Code == "not_found" && ae.Message == "No such device." {
		return ErrDeviceGone
	}
	return err
}
