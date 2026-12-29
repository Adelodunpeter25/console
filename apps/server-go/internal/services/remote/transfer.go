package remote

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
)

// Bundles travel as files named by their content, so a cut transfer goes on
// where it stopped and a damaged one is never used.

type transferRef struct {
	Sha    string `json:"sha"`
	Offset int64  `json:"offset,omitempty"`
}

type transferOffset struct {
	Offset int64 `json:"offset"`
}

var shaPattern = regexp.MustCompile(`^[0-9a-f]{64}$`)

// bundlesKept is how long an unfinished or uncollected bundle stays on disk.
const bundlesKept = 24 * time.Hour

type bundleStore struct{ dir string }

func (s *Service) inbox(peerID string) bundleStore {
	return bundleStore{filepath.Join(s.Dir, "remote", "in", peerID)}
}

func (s *Service) outbox(peerID string) bundleStore {
	return bundleStore{filepath.Join(s.Dir, "remote", "back", peerID)}
}

func (b bundleStore) path(sha string) (string, error) {
	if !shaPattern.MatchString(sha) {
		return "", refusedf("bad transfer id")
	}
	return filepath.Join(b.dir, sha+".bundle"), nil
}

func (b bundleStore) offset(in transferRef) (transferOffset, error) {
	path, err := b.path(in.Sha)
	if err != nil {
		return transferOffset{}, err
	}
	b.sweep()
	info, err := os.Stat(path)
	if errors.Is(err, os.ErrNotExist) {
		return transferOffset{}, nil
	}
	if err != nil {
		return transferOffset{}, err
	}
	return transferOffset{Offset: info.Size()}, nil
}

func (b bundleStore) receive(in transferRef, body io.Reader, size int64) error {
	path, err := b.path(in.Sha)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(b.dir, 0o700); err != nil {
		return err
	}
	f, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY, 0o600)
	if err != nil {
		return err
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil {
		return err
	}
	if in.Offset != info.Size() {
		return refusedf("the transfer has to continue at byte %d", info.Size())
	}
	if _, err := f.Seek(in.Offset, io.SeekStart); err != nil {
		return err
	}
	if _, err := io.CopyN(f, body, size); err != nil {
		return err
	}
	return f.Sync()
}

func (b bundleStore) open(in transferRef) (io.ReadCloser, int64, error) {
	path, err := b.path(in.Sha)
	if err != nil {
		return nil, 0, err
	}
	f, err := os.Open(path)
	if err != nil {
		return nil, 0, refusedf("that transfer is no longer available")
	}
	info, err := f.Stat()
	if err == nil && in.Offset > info.Size() {
		err = refusedf("that transfer is shorter than asked for")
	}
	if err == nil {
		_, err = f.Seek(in.Offset, io.SeekStart)
	}
	if err != nil {
		_ = f.Close()
		return nil, 0, err
	}
	return f, info.Size() - in.Offset, nil
}

// verified returns the file once all of it has arrived. A file that is
// complete but wrong is removed, so the next try starts over.
func (b bundleStore) verified(sha string) (string, error) {
	path, err := b.path(sha)
	if err != nil {
		return "", err
	}
	got, _, err := fileSha(path)
	if err != nil {
		return "", err
	}
	if got != sha {
		_ = os.Remove(path)
		return "", errors.New("the code arrived damaged; send it again")
	}
	return path, nil
}

// adopt moves a finished bundle in under its content's name.
func (b bundleStore) adopt(file string) (sha string, size int64, err error) {
	if err := os.MkdirAll(b.dir, 0o700); err != nil {
		return "", 0, err
	}
	b.sweep()
	sha, size, err = fileSha(file)
	if err != nil {
		return "", 0, err
	}
	path, err := b.path(sha)
	if err != nil {
		return "", 0, err
	}
	return sha, size, os.Rename(file, path)
}

func (b bundleStore) sweep() {
	entries, _ := os.ReadDir(b.dir)
	for _, e := range entries {
		if info, err := e.Info(); err == nil && !e.IsDir() && time.Since(info.ModTime()) > bundlesKept {
			_ = os.Remove(filepath.Join(b.dir, e.Name()))
		}
	}
}

func fileSha(path string) (string, int64, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", 0, err
	}
	defer f.Close()
	h := sha256.New()
	n, err := io.Copy(h, f)
	return hex.EncodeToString(h.Sum(nil)), n, err
}

// transferTries is how many times in a row a transfer may fail without moving
// any bytes before it is given up.
const transferTries = 8

// counted reports how far into a file a reader is.
type counted struct {
	io.Reader
	at   int64
	seen func(at int64)
}

func (c *counted) Read(b []byte) (int, error) {
	n, err := c.Reader.Read(b)
	c.at += int64(n)
	c.seen(c.at)
	return n, err
}

// upload sends a bundle, going on where an earlier try stopped. seen, if set,
// hears how much of it has gone.
func (s *Service) upload(ctx context.Context, peer cloudauth.Peer, path, sha string, size int64, seen func(sent, total int64)) error {
	f, err := os.Open(path)
	if err != nil {
		return err
	}
	defer f.Close()
	return retryTransfer(ctx, func() (int64, bool, error) {
		var at transferOffset
		if err := s.exchange(ctx, peer, "putOffset", transferRef{Sha: sha}, &at, nil, 0, nil); err != nil {
			return 0, false, err
		}
		if at.Offset >= size {
			return at.Offset, true, nil
		}
		if _, err := f.Seek(at.Offset, io.SeekStart); err != nil {
			return at.Offset, false, err
		}
		var body io.Reader = f
		if seen != nil {
			body = &counted{f, at.Offset, func(at int64) { seen(at, size) }}
		}
		// The size is read again next time round, so only that says it is done.
		return at.Offset, false, s.exchange(ctx, peer, "put", transferRef{Sha: sha, Offset: at.Offset}, nil, body, size-at.Offset, nil)
	})
}

// download fetches a bundle into path, going on where an earlier try stopped.
func (s *Service) download(ctx context.Context, peer cloudauth.Peer, path, sha string, size int64) error {
	f, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY, 0o600)
	if err != nil {
		return err
	}
	defer f.Close()
	err = retryTransfer(ctx, func() (int64, bool, error) {
		at, err := f.Seek(0, io.SeekEnd)
		if err != nil || at >= size {
			return at, err == nil, err
		}
		return at, false, s.exchange(ctx, peer, "get", transferRef{Sha: sha, Offset: at}, nil, nil, 0, f)
	})
	if err != nil {
		return err
	}
	if got, _, err := fileSha(path); err != nil || got != sha {
		_ = os.Remove(path)
		return errors.New("the changes arrived damaged; try again")
	}
	return nil
}

// retryTransfer repeats step until it is done. step reports how far the
// transfer had come before it ran.
func retryTransfer(ctx context.Context, step func() (at int64, done bool, err error)) error {
	last, failures := int64(-1), 0
	for {
		at, done, err := step()
		if done && err == nil {
			return nil
		}
		if ctx.Err() != nil {
			return context.Cause(ctx)
		}
		if at > last {
			last, failures = at, 0
		}
		if err == nil {
			continue
		}
		if failures++; failures >= transferTries || isRefused(err) {
			return err
		}
		if err := sleep(ctx, 2*time.Second); err != nil {
			return err
		}
	}
}

func sleep(ctx context.Context, d time.Duration) error {
	timer := time.NewTimer(d)
	defer timer.Stop()
	select {
	case <-timer.C:
		return nil
	case <-ctx.Done():
		return context.Cause(ctx)
	}
}
