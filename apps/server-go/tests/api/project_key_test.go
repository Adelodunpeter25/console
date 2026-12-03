package tests

import (
	"testing"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
)

func TestProjectKeyJoinsEveryFormOfOneRemote(t *testing.T) {
	want := "remote:github.com/owner/repo"
	for _, remote := range []string{
		"https://github.com/owner/repo",
		"https://github.com/owner/repo.git",
		"https://github.com/owner/repo/",
		"http://github.com/owner/repo.git",
		"git@github.com:owner/repo.git",
		"git@github.com:owner/repo",
		"ssh://git@github.com/owner/repo.git",
		"git://github.com/owner/repo.git",
		"https://user:token@github.com/owner/repo.git",
		"HTTPS://GitHub.com/Owner/Repo.git",
	} {
		if got := projects.ProjectKey(remote, "srv-1", "/p"); got != want {
			t.Errorf("remote %q: got %q, want %q", remote, got, want)
		}
	}
}

func TestProjectKeyIgnoresServerAndFolderWhenThereIsARemote(t *testing.T) {
	a := projects.ProjectKey("git@github.com:o/r.git", "srv-1", "/Users/a/code/r")
	b := projects.ProjectKey("https://github.com/o/r", "srv-2", "/home/b/r")
	if a != b {
		t.Fatalf("same repo on two servers must share a key: %q vs %q", a, b)
	}
}

func TestProjectKeyKeepsCaseOutsideGitHub(t *testing.T) {
	a := projects.ProjectKey("https://gitlab.com/Group/Repo.git", "s", "/p")
	b := projects.ProjectKey("https://gitlab.com/group/repo.git", "s", "/p")
	if a == b {
		t.Fatalf("a non-GitHub path is case-sensitive: %q", a)
	}
}

func TestProjectKeyKeepsThePortSoServicesStayApart(t *testing.T) {
	a := projects.ProjectKey("ssh://git@git.example.com:2222/team/app.git", "s", "/p")
	b := projects.ProjectKey("ssh://git@git.example.com:2200/team/app.git", "s", "/p")
	if a == b || a != "remote:git.example.com:2222/team/app" {
		t.Fatalf("port must stay in the key: %q / %q", a, b)
	}
}

func TestProjectKeyWithNoRemoteNeverMatchesAnotherServer(t *testing.T) {
	a := projects.ProjectKey("", "srv-1", "/work/app")
	b := projects.ProjectKey("", "srv-2", "/work/app")
	if a == b {
		t.Fatalf("no-remote projects on different servers must not merge: %q", a)
	}
	if a != "host:srv-1:/work/app" {
		t.Fatalf("unexpected fallback key %q", a)
	}
}

func TestProjectKeyTreatsAnUnparseableRemoteAsNone(t *testing.T) {
	for _, bad := range []string{"", "   ", "not a url", "https://", "git@host:"} {
		got := projects.ProjectKey(bad, "srv-1", "/p")
		if got != "host:srv-1:/p" {
			t.Errorf("remote %q should fall back, got %q", bad, got)
		}
	}
}
