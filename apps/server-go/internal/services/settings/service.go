// Model-role settings persisted to settings.json (load/save/patch semantics).
package settings

import (
	"github.com/MoeForge/moego/json"
	"os"
	"path/filepath"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

var settingsRoles = []string{"vision", "smol"}

// VisionSettings controls the vision-role handoff for read_file images.
type VisionSettings struct {
	// DescribeImages is the kill switch for the vision handoff. Omitted (nil)
	// means enabled, the default.
	DescribeImages *bool `json:"describeImages,omitempty"`
}

// DescribeImagesEnabled reports whether the vision handoff is on (default).
func (v VisionSettings) DescribeImagesEnabled() bool {
	return v.DescribeImages == nil || *v.DescribeImages
}

// DeviceSettings controls simulators and emulators.
type DeviceSettings struct {
	// ShutdownAfterMinutes shuts down a device that Console started while this
	// was set, once it was unused for this long. Zero, the default, is never.
	ShutdownAfterMinutes int `json:"shutdownAfterMinutes,omitempty"`
}

type Settings struct {
	ModelRoles map[string]string `json:"modelRoles"`
	Vision     VisionSettings    `json:"vision"`
	Devices    DeviceSettings    `json:"devices"`
}

type Service struct{}

func NewService() *Service { return &Service{} }

func settingsPath() string {
	if p := os.Getenv("CONSOLE_SETTINGS_PATH"); p != "" {
		return p
	}
	return filepath.Join(utils.ConsoleStorageDir(), "settings.json")
}

func (s *Service) Load() Settings {
	data, err := os.ReadFile(settingsPath())
	if err != nil {
		return Settings{ModelRoles: map[string]string{}}
	}
	var parsed Settings
	if err := json.Unmarshal(data, &parsed); err != nil {
		return Settings{ModelRoles: map[string]string{}}
	}
	if parsed.ModelRoles == nil {
		parsed.ModelRoles = map[string]string{}
	}
	// Keep only known roles with non-empty values.
	clean := map[string]string{}
	for _, role := range settingsRoles {
		if v := strings.TrimSpace(parsed.ModelRoles[role]); v != "" {
			clean[role] = v
		}
	}
	return Settings{ModelRoles: clean, Vision: parsed.Vision, Devices: parsed.Devices}
}

// IsModelRole reports whether the role is a known console model role.
func IsModelRole(role string) bool {
	for _, r := range settingsRoles {
		if r == role {
			return true
		}
	}
	return false
}

// Patch merges the patch onto current roles: mentioned roles are set
// (empty/null clears), unmentioned roles are left untouched.
func (s *Service) Patch(patch map[string]*string) (Settings, error) {
	current := s.Load()
	merged := map[string]string{}
	for k, v := range current.ModelRoles {
		merged[k] = v
	}
	for _, role := range settingsRoles {
		value, ok := patch[role]
		if !ok {
			continue
		}
		if value == nil || strings.TrimSpace(*value) == "" {
			delete(merged, role)
			continue
		}
		merged[role] = strings.TrimSpace(*value)
	}
	result := Settings{ModelRoles: merged, Vision: current.Vision, Devices: current.Devices}
	data, err := json.MarshalIndent(result, "", "  ")
	if err != nil {
		return current, err
	}
	path := settingsPath()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return current, err
	}
	if err := os.WriteFile(path, append(data, '\n'), 0o644); err != nil {
		return current, err
	}
	return result, nil
}
