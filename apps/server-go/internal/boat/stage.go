package boat

import (
	"archive/tar"
	"compress/gzip"
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// PrepareArchive tars a local project folder on the host. Call it right after
// Create so compression overlaps boat's provisioning; InstallArchive uploads
// the result once the sandbox is ready. Caller removes the temp archive.
func PrepareArchive(source, cwd string) (archivePath string, size int64, err error) {
	files, err := projectFiles(source)
	if err != nil {
		return "", 0, err
	}
	tmp, err := os.CreateTemp("", "console-boat-*.tar.gz")
	if err != nil {
		return "", 0, err
	}
	defer func() {
		if err != nil {
			_ = os.Remove(tmp.Name())
		}
	}()
	gz := gzip.NewWriter(tmp)
	tw := tar.NewWriter(gz)
	for _, rel := range files {
		if err := addToTar(tw, source, rel); err != nil {
			_ = tw.Close()
			_ = gz.Close()
			_ = tmp.Close()
			return "", 0, err
		}
	}
	if err := tw.Close(); err != nil {
		_ = gz.Close()
		_ = tmp.Close()
		return "", 0, err
	}
	if err := gz.Close(); err != nil {
		_ = tmp.Close()
		return "", 0, err
	}
	if err := tmp.Close(); err != nil {
		return "", 0, err
	}
	info, err := os.Stat(tmp.Name())
	if err != nil {
		return "", 0, err
	}
	return tmp.Name(), info.Size(), nil
}

// InstallArchive uploads a prepared tar through a signed URL and extracts it
// into /home/user/<cwd>.
func (c *Client) InstallArchive(ctx context.Context, id, archivePath, cwd string, size int64) error {
	f, err := os.Open(archivePath)
	if err != nil {
		return err
	}
	defer f.Close()
	remote := "/tmp/console-spike-" + utils.RandomCodename() + ".tar.gz"
	uploadURL, err := c.UploadURL(ctx, id, remote)
	if err != nil {
		return fmt.Errorf("get boat upload url: %w", err)
	}
	if err := c.PutUpload(ctx, uploadURL, f, size); err != nil {
		return err
	}
	res, err := c.RunCommand(ctx, id, CommandOptions{
		Command: "mkdir -p '/home/user/" + cwd + "' && tar -xzf '" + remote +
			"' -C '/home/user/" + cwd + "' && rm -f '" + remote + "'",
	})
	if err != nil {
		return err
	}
	if err := CheckResult(res); err != nil {
		return fmt.Errorf("extract staged files: %w", err)
	}
	return nil
}

// PushProject is PrepareArchive + InstallArchive for callers that do not need
// to overlap compression with sandbox provisioning.
func (c *Client) PushProject(ctx context.Context, id, source string) (string, error) {
	cwd := "console/" + utils.RandomCodename()
	archivePath, size, err := PrepareArchive(source, cwd)
	if err != nil {
		return "", err
	}
	defer os.Remove(archivePath)
	if err := c.InstallArchive(ctx, id, archivePath, cwd, size); err != nil {
		return "", err
	}
	return cwd, nil
}

// LocalGitHubURL reads the project's origin remote and returns a canonical
// https://github.com/owner/repo.git URL, or "" for projects without one.
func LocalGitHubURL(source string) (string, error) {
	out, err := exec.Command("git", "-C", source, "remote", "get-url", "origin").Output()
	if err != nil {
		return "", nil
	}
	return githubHTTPS(strings.TrimSpace(string(out)))
}

func githubHTTPS(raw string) (string, error) {
	if strings.HasPrefix(raw, "git@github.com:") {
		raw = "https://github.com/" + strings.TrimPrefix(raw, "git@github.com:")
	}
	u, err := url.Parse(raw)
	if err != nil || u.Scheme != "https" || u.Host != "github.com" || u.User != nil ||
		u.RawQuery != "" || u.RawFragment != "" {
		return "", nil
	}
	parts := strings.Split(strings.Trim(u.Path, "/"), "/")
	if len(parts) != 2 || !validGitHubName(parts[0]) || !validGitHubName(strings.TrimSuffix(parts[1], ".git")) {
		return "", fmt.Errorf("invalid GitHub URL %q", raw)
	}
	return "https://github.com/" + parts[0] + "/" + strings.TrimSuffix(parts[1], ".git") + ".git", nil
}

func validGitHubName(s string) bool {
	if s == "" || s == "." || s == ".." {
		return false
	}
	for _, r := range s {
		if !((r >= 'a' && r <= 'z') || (r >= 'A' && r <= 'Z') || (r >= '0' && r <= '9') || r == '.' || r == '_' || r == '-') {
			return false
		}
	}
	return true
}

// CloneFromGitHub clones a public GitHub repository directly inside the boat
// VM. depth > 0 passes --depth to keep disk and clone time down; depth == 0
// fetches full history.
func (c *Client) CloneFromGitHub(ctx context.Context, id, repoURL, cwd string, depth int) error {
	canonical, err := githubHTTPS(repoURL)
	if err != nil {
		return err
	}
	if canonical == "" {
		return fmt.Errorf("not a public GitHub URL: %q", repoURL)
	}
	depthArg := ""
	if depth > 0 {
		depthArg = fmt.Sprintf(" --depth %d", depth)
	}
	res, err := c.RunCommand(ctx, id, CommandOptions{
		Command:        "mkdir -p '/home/user/" + cwd + "' && GIT_TERMINAL_PROMPT=0 git clone --quiet" + depthArg + " '" + canonical + "' '/home/user/" + cwd + "'",
		Env:            map[string]string{"GIT_TERMINAL_PROMPT": "0"},
		TimeoutSeconds: 300,
	})
	if err != nil {
		return err
	}
	if err := CheckResult(res); err != nil {
		return fmt.Errorf("git clone: %w", err)
	}
	return nil
}

// CheckResult turns a failed command response into an error carrying stderr.
func CheckResult(res *CommandResult) error {
	if res.ProcessID > 0 && res.ExitCode == nil {
		return nil // detached command: no exit code yet
	}
	if res.ExitCode != nil && *res.ExitCode == 0 {
		return nil
	}
	msg := strings.TrimSpace(res.Stderr)
	if msg == "" {
		msg = strings.TrimSpace(res.Stdout)
	}
	if msg == "" {
		msg = "command failed"
	}
	if res.TimedOut {
		msg = "command timed out: " + msg
	}
	return errors.New(msg)
}

// WriteText writes a small UTF-8 file through the JSON file API, which is the
// path the editor and tool layer will use for individual files.
func (c *Client) WriteText(ctx context.Context, id, filePath, content string) error {
	return c.do(ctx, http.MethodPut, "/sandboxes/"+url.PathEscape(id)+"/files",
		map[string]string{"path": filePath, "content": content, "encoding": "utf8"}, nil, nil)
}

// WriteFiles writes small files concurrently; sequential 1 KB writes take
// ~226 ms each, so parallelizing cuts editor/tool sync latency.
func (c *Client) WriteFiles(ctx context.Context, id string, files map[string]string, workers int) error {
	if workers < 1 {
		workers = 1
	}
	jobs := make(chan [2]string)
	var wg sync.WaitGroup
	var once sync.Once
	var firstErr error
	setErr := func(err error) { once.Do(func() { firstErr = err }) }
	for range workers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for job := range jobs {
				if err := c.WriteText(ctx, id, job[0], job[1]); err != nil {
					setErr(err)
				}
			}
		}()
	}
	for p, content := range files {
		jobs <- [2]string{p, content}
	}
	close(jobs)
	wg.Wait()
	return firstErr
}

func projectFiles(source string) ([]string, error) {
	abs, err := filepath.Abs(source)
	if err != nil {
		return nil, err
	}
	info, err := os.Stat(abs)
	if err != nil || !info.IsDir() {
		return nil, fmt.Errorf("source is not a directory: %s", source)
	}
	files, isGit := box.SourceFiles(abs)
	if isGit {
		if st, err := os.Lstat(filepath.Join(abs, ".git")); err == nil && st.IsDir() {
			gitFiles, err := walkFiles(abs, ".git", nil)
			if err != nil {
				return nil, err
			}
			files = append(files, gitFiles...)
		}
	} else {
		files, err = walkFiles(abs, ".", skipGenerated)
		if err != nil {
			return nil, err
		}
	}
	sort.Strings(files)
	return files, nil
}

func walkFiles(root, rel string, skip func(string) bool) ([]string, error) {
	var out []string
	err := filepath.WalkDir(filepath.Join(root, rel), func(p string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		name, err := filepath.Rel(root, p)
		if err != nil {
			return err
		}
		name = filepath.ToSlash(name)
		if name == "." {
			return nil
		}
		if skip != nil && skip(name) {
			if d.IsDir() {
				return filepath.SkipDir
			}
			return nil
		}
		out = append(out, name)
		return nil
	})
	return out, err
}

func skipGenerated(rel string) bool {
	if rel == ".box-tmp" || rel == ".box-cache" {
		return true
	}
	for _, part := range strings.Split(rel, "/") {
		switch part {
		case "node_modules", "target", ".build", "DerivedData", ".gradle", ".next", "dist", "build", "Pods", ".venv", "__pycache__", ".cache", "coverage":
			return true
		}
	}
	return false
}

func addToTar(tw *tar.Writer, root, rel string) error {
	full := filepath.Join(root, filepath.FromSlash(rel))
	info, err := os.Lstat(full)
	if err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	hdr, err := tar.FileInfoHeader(info, "")
	if err != nil {
		return err
	}
	hdr.Name = rel
	if info.Mode()&os.ModeSymlink != 0 {
		link, err := os.Readlink(full)
		if err != nil {
			return err
		}
		hdr.Linkname = filepath.ToSlash(link)
	}
	if err := tw.WriteHeader(hdr); err != nil {
		return err
	}
	if !info.Mode().IsRegular() {
		return nil
	}
	f, err := os.Open(full)
	if err != nil {
		return err
	}
	defer f.Close()
	_, err = io.Copy(tw, f)
	return err
}
