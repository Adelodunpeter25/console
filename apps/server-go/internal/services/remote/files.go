package remote

import (
	"context"
	"io"
	"os"
	"path/filepath"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
)

// maxFile bounds a file fetched to be shown in the chat.
const maxFile = 512 << 20

type fileRequest struct {
	Path string `json:"path"`
}

type packedFile struct {
	Name string `json:"name"`
	Sha  string `json:"sha"`
	Size int64  `json:"size"`
}

// packFile copies one file to where the chat's server collects it, so that it
// cannot change halfway.
func (s *Service) packFile(ctx context.Context, peer cloudauth.Peer, chat string, in fileRequest) (packedFile, error) {
	owner := ownerOf(peer.ID, chat)
	dir, _, err := s.guestDir(owner)
	if err != nil {
		return packedFile{}, err
	}
	path, err := s.Runner.Locate(owner, dir, in.Path)
	if err != nil {
		return packedFile{}, err
	}
	// Checked before it is opened: opening a pipe would wait for a writer.
	info, err := os.Stat(path)
	switch {
	case err != nil:
		return packedFile{}, refusedf("cannot read %s: %v", in.Path, err)
	case !info.Mode().IsRegular():
		return packedFile{}, refusedf("%s is not a file", in.Path)
	case info.Size() > maxFile:
		return packedFile{}, refusedf("%s is %d MB; files up to %d MB can be shown from another server", in.Path, info.Size()>>20, maxFile>>20)
	}
	from, err := os.Open(path)
	if err != nil {
		return packedFile{}, refusedf("cannot read %s: %v", in.Path, err)
	}
	defer from.Close()
	box := s.outbox(peer.ID)
	if err := os.MkdirAll(box.dir, 0o700); err != nil {
		return packedFile{}, err
	}
	copied := filepath.Join(box.dir, randomID()+".tmp")
	defer os.Remove(copied)
	to, err := os.OpenFile(copied, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o600)
	if err != nil {
		return packedFile{}, err
	}
	_, err = io.Copy(to, io.LimitReader(from, maxFile))
	if closeErr := to.Close(); err == nil {
		err = closeErr
	}
	if err != nil {
		return packedFile{}, err
	}
	out := packedFile{Name: filepath.Base(path)}
	out.Sha, out.Size, err = box.adopt(copied)
	return out, err
}

// FetchFile copies one file from another server and returns its path here. It
// is kept as long as the chat.
func (s *Service) FetchFile(ctx context.Context, server, chat, path string) (string, error) {
	peer, err := s.find(ctx, server)
	if err != nil {
		return "", err
	}
	if err := s.remember(chat, peer); err != nil {
		return "", err
	}
	var packed packedFile
	if err := s.do(ctx, peer, chat, "file", fileRequest{Path: path}, &packed); err != nil {
		return "", err
	}
	if !shaPattern.MatchString(packed.Sha) || packed.Size < 0 || packed.Size > maxFile {
		return "", refusedf("%s sent something that is not a file", cleanName(peer.Name))
	}
	dir, err := s.chatDir(chat)
	if err != nil {
		return "", err
	}
	dir = filepath.Join(dir, "files", packed.Sha[:16])
	file := filepath.Join(dir, fileName(packed.Name))
	if have, _, err := fileSha(file); err == nil && have == packed.Sha {
		return file, nil
	}
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return "", err
	}
	part := file + ".part"
	if err := s.download(ctx, peer, part, packed.Sha, packed.Size); err != nil {
		return "", err
	}
	return file, os.Rename(part, file)
}

// fileName makes the name another server gave a file safe to use here.
func fileName(name string) string {
	name = strings.Map(func(r rune) rune {
		if r < ' ' || strings.ContainsRune(`<>:"/\|?*`, r) {
			return '_'
		}
		return r
	}, name)
	name = strings.TrimLeft(strings.TrimRight(name, " ."), ".")
	if ext := filepath.Ext(name); len(name) > 120 && len(ext) <= 10 {
		name = strings.ToValidUTF8(name[:100], "") + ext
	}
	if name == "" || len(name) > 120 {
		return "file"
	}
	return name
}
