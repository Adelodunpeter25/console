package cloudauth

import "context"

// AccountPrompt is a global prompt on its way to or from the account. Version is
// the account version it matches; 0 means the account has not seen it.
type AccountPrompt struct {
	ID        string `json:"id"`
	Name      string `json:"name"`
	Content   string `json:"content"`
	Enabled   bool   `json:"enabled"`
	Version   int    `json:"version"`
	CreatedAt int64  `json:"created_at"`
	UpdatedAt int64  `json:"updated_at"`
}

type PromptsRequest struct {
	// Now lets the account correct for this machine's clock.
	Now     int64           `json:"now"`
	Local   []AccountPrompt `json:"local"`
	Deleted map[string]int  `json:"deleted"`
	Applied map[string]int  `json:"applied"`
}

type PromptsReply struct {
	Revision int64           `json:"revision"`
	Prompts  []AccountPrompt `json:"prompts"`
	Removed  []string        `json:"removed"`
}

// SyncPrompts uploads the global prompts that changed here and returns what to apply.
func (s *Service) SyncPrompts(ctx context.Context, req PromptsRequest) (*PromptsReply, error) {
	cred := s.Credential()
	if cred == nil || cred.AccountID == "" {
		return nil, ErrNotEnrolled
	}
	var reply PromptsReply
	err := newClient(cred.API).do(ctx, "POST", "/v1/servers/prompts/sync", cred.AccountID+"."+cred.ServerID+"."+cred.Secret, req, &reply)
	if err != nil {
		return nil, err
	}
	return &reply, nil
}
