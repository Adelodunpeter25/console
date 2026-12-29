package cloudauth

import "context"

// LocalSkill is a skill file found on this machine.
type LocalSkill struct {
	Name        string `json:"name"`
	Content     string `json:"content"`
	Checksum    string `json:"checksum"`
	BaseVersion int    `json:"base_version"`
	Mtime       int64  `json:"mtime"`
}

type SkillsRequest struct {
	FirstSync bool           `json:"first_sync"`
	Local     []LocalSkill   `json:"local"`
	Applied   map[string]int `json:"applied"`
}

type MirroredSkill struct {
	Key     string `json:"key"`
	Content string `json:"content"`
	Version int    `json:"version"`
}

type SkillsReply struct {
	Revision int64           `json:"revision"`
	Skills   []MirroredSkill `json:"skills"`
	Removed  []string        `json:"removed"`
}

// SyncSkills uploads the skills that changed here and returns what to mirror.
func (s *Service) SyncSkills(ctx context.Context, req SkillsRequest) (*SkillsReply, error) {
	cred := s.Credential()
	if cred == nil || cred.AccountID == "" {
		return nil, ErrNotEnrolled
	}
	var reply SkillsReply
	err := newClient(cred.API).do(ctx, "POST", "/v1/servers/skills/sync", cred.AccountID+"."+cred.ServerID+"."+cred.Secret, req, &reply)
	if err != nil {
		return nil, err
	}
	return &reply, nil
}
