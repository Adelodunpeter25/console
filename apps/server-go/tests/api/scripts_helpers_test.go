package tests

import (
	"os"
	"path/filepath"
	"testing"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
	terminalsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/terminal"
)

func newScriptService(t *testing.T) (*projects.ProjectScriptsService, string, string) {
	scripts, _, projectID, root := newScriptServiceWithPorts(t)
	return scripts, projectID, root
}

func newScriptServiceWithPorts(t *testing.T) (*projects.ProjectScriptsService, *terminalsvc.PortRegistry, string, string) {
	t.Helper()
	manager, err := db.Open(db.OpenOptions{Path: ":memory:"})
	if err != nil {
		t.Fatalf("open db: %v", err)
	}
	t.Cleanup(manager.Close)
	projects := projects.NewProjectService(manager)
	root := t.TempDir()
	proj, err := projects.Create(projectssvc.CreateProjectOptions{Name: "P", Dir: root})
	if err != nil {
		t.Fatalf("create project: %v", err)
	}
	ports := terminalsvc.NewPortRegistry()
	t.Cleanup(ports.CloseAll)
	return projectssvc.NewProjectScriptsService(projects, ports), ports, proj.ID, root
}

func writeConsoleToml(t *testing.T, root, content string) {
	t.Helper()
	if err := os.WriteFile(filepath.Join(root, "console.toml"), []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}
