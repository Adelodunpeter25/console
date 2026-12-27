package run

import (
	promptsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/prompt"
)

// SetSavedPrompts attaches the saved-prompt store backing the
// console.savedPrompt.* tools (nil-safe: without it the tools report
// unavailable).
func (s *Service) SetSavedPrompts(store *promptsvc.Service) {
	s.mu.Lock()
	s.savedPrompts = store
	manager := s.consoleManager
	s.mu.Unlock()
	if manager != nil {
		manager.SetSavedPrompts(store)
	}
}

func (s *Service) savedPromptStore() *promptsvc.Service {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.savedPrompts
}
