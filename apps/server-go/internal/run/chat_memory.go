// What the server keeps in memory per chat between runs, and when it lets go.
package run

import "slices"

// maxWarmChats is how many recently used chats keep their prompt and
// compaction in memory. Both are also saved with the chat, so an older one
// reloads them exactly as it would after a restart.
const maxWarmChats = 64

// touchChat marks a chat as just used and frees the chats beyond maxWarmChats.
func (s *Service) touchChat(sessionID string) {
	s.mu.Lock()
	if i := slices.Index(s.recentChats, sessionID); i >= 0 {
		s.recentChats = slices.Delete(s.recentChats, i, i+1)
	}
	s.recentChats = append(s.recentChats, sessionID)
	var cold []string
	excess := len(s.recentChats) - maxWarmChats
	s.recentChats = slices.DeleteFunc(s.recentChats, func(id string) bool {
		if len(cold) >= excess || id == sessionID || s.active[id] != nil {
			return false
		}
		if _, busy := compacting.Load(id); busy {
			return false
		}
		cold = append(cold, id)
		return true
	})
	s.mu.Unlock()
	for _, id := range cold {
		s.prompts.forget(id)
		s.compactions.forget(id)
	}
}

// forgetChat drops everything held for a deleted chat. A restored one reads its
// prompt and compaction back.
func (s *Service) forgetChat(sessionID string) {
	s.mu.Lock()
	s.recentChats = slices.DeleteFunc(s.recentChats, func(id string) bool { return id == sessionID })
	s.mu.Unlock()
	s.prompts.forget(sessionID)
	s.compactions.forget(sessionID)
	s.invalidateContextCache(sessionID)
	s.groups.forget(sessionID)
	if m := s.CodemodeManager(); m != nil {
		m.Drop(sessionID)
	}
}
