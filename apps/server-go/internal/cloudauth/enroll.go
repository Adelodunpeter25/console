package cloudauth

import (
	"context"
	"fmt"
	"net/url"
	"time"
)

// Machine describes this host to the account.
type Machine struct {
	Name     string
	Platform string
}

func finish(dir, api string, machineSecret, serverID, accountID, account string) (*Credential, error) {
	cred := Credential{API: api, ServerID: serverID, AccountID: accountID, Secret: machineSecret, Account: account}
	if err := SaveCredential(dir, cred); err != nil {
		return nil, err
	}
	return &cred, nil
}

// EnrollWithCode redeems a one-time code created in an app.
func EnrollWithCode(ctx context.Context, dir, api, code string, m Machine) (*Credential, error) {
	secret, hash, err := newSecret()
	if err != nil {
		return nil, err
	}
	var out struct {
		ServerID  string `json:"server_id"`
		AccountID string `json:"account_id"`
		Account   string `json:"account"`
	}
	err = newClient(api).do(ctx, "POST", "/v1/enroll/code", "", map[string]string{
		"code": code, "secret_hash": hash, "machine_name": m.Name, "platform": m.Platform,
	}, &out)
	if err != nil {
		return nil, err
	}
	return finish(dir, api, secret, out.ServerID, out.AccountID, out.Account)
}

// Request is a pending email enrollment. Show CheckCode to the user; it must
// match what the app displays.
type Request struct {
	CheckCode string
	ExpiresAt time.Time
	token     string
	secret    string
}

// RequestEnrollment asks the account owned by email to approve this machine.
func RequestEnrollment(ctx context.Context, api, email string, m Machine) (*Request, error) {
	secret, hash, err := newSecret()
	if err != nil {
		return nil, err
	}
	var out struct {
		Request   string `json:"request"`
		CheckCode string `json:"check_code"`
		ExpiresAt int64  `json:"expires_at"`
	}
	err = newClient(api).do(ctx, "POST", "/v1/enroll/request", "", map[string]string{
		"email": email, "secret_hash": hash, "machine_name": m.Name, "platform": m.Platform,
	}, &out)
	if err != nil {
		return nil, err
	}
	return &Request{CheckCode: out.CheckCode, ExpiresAt: time.UnixMilli(out.ExpiresAt), token: out.Request, secret: secret}, nil
}

// Wait polls until the request is approved, rejected or expired.
func (r *Request) Wait(ctx context.Context, dir, api string, interval time.Duration) (*Credential, error) {
	c := newClient(api)
	for {
		var s struct {
			Status    string `json:"status"`
			ServerID  string `json:"server_id"`
			AccountID string `json:"account_id"`
		}
		if err := c.do(ctx, "GET", "/v1/enroll/status?request="+url.QueryEscape(r.token), "", nil, &s); err != nil {
			return nil, err
		}
		switch s.Status {
		case "approved":
			return finish(dir, api, r.secret, s.ServerID, s.AccountID, "")
		case "rejected":
			return nil, fmt.Errorf("the request was declined")
		case "expired":
			return nil, fmt.Errorf("the request expired")
		}
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-time.After(interval):
		}
	}
}
