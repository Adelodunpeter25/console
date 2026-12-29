package remote

import (
	"archive/tar"
	"bufio"
	"compress/gzip"
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path"
	"path/filepath"
	"slices"
	"strings"
)

// Item is a file or folder on this server and its name in an archive.
type Item struct{ Name, Path string }

// notMoved are folders that are made again on the other server.
var notMoved = []string{"node_modules", ".pnpm-store", ".venv", "venv", "__pycache__", ".tox", ".mypy_cache",
	".pytest_cache", ".ruff_cache", ".gradle", ".next", ".turbo", ".parcel-cache", ".ds_store"}

// writeArchive packs items into file. What is not a file, folder or symbolic
// link is left out.
func writeArchive(ctx context.Context, file string, items []Item) (err error) {
	f, err := os.OpenFile(file, os.O_CREATE|os.O_TRUNC|os.O_WRONLY, 0o600)
	if err != nil {
		return err
	}
	defer func() {
		if closeErr := f.Close(); err == nil {
			err = closeErr
		}
	}()
	buffer := bufio.NewWriterSize(f, 1<<20)
	zip, _ := gzip.NewWriterLevel(buffer, gzip.BestSpeed)
	out := tar.NewWriter(zip)
	for _, item := range items {
		if err := archiveItem(ctx, out, item); err != nil {
			return err
		}
	}
	return errors.Join(out.Close(), zip.Close(), buffer.Flush())
}

func archiveItem(ctx context.Context, out *tar.Writer, item Item) error {
	return filepath.WalkDir(item.Path, func(at string, d fs.DirEntry, err error) error {
		if err == nil {
			err = context.Cause(ctx)
		}
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(item.Path, at)
		if err != nil {
			return err
		}
		if rel != "." && slices.Contains(notMoved, strings.ToLower(d.Name())) {
			if d.IsDir() {
				return filepath.SkipDir
			}
			return nil
		}
		info, err := d.Info()
		if err != nil {
			return err
		}
		link := ""
		switch {
		case info.Mode()&fs.ModeSymlink != 0:
			if link, err = os.Readlink(at); err != nil {
				return err
			}
		case !info.IsDir() && !info.Mode().IsRegular():
			return nil
		}
		head, err := tar.FileInfoHeader(info, filepath.ToSlash(link))
		if err != nil {
			return err
		}
		head.Name = path.Join(item.Name, filepath.ToSlash(rel))
		// Who owns a file here means nothing there.
		head.Uid, head.Gid, head.Uname, head.Gname = 0, 0, "", ""
		if !info.Mode().IsRegular() {
			return out.WriteHeader(head)
		}
		from, err := os.Open(at)
		if err != nil {
			return err
		}
		defer from.Close()
		if err := out.WriteHeader(head); err != nil {
			return err
		}
		if _, err := io.CopyN(out, from, info.Size()); err != nil {
			return fmt.Errorf("%s changed while it was read: %w", at, err)
		}
		return nil
	})
}

// readArchive unpacks file. The first part of each name picks the folder it
// goes to; other names are refused.
func readArchive(ctx context.Context, file string, into map[string]string) error {
	f, err := os.Open(file)
	if err != nil {
		return err
	}
	defer f.Close()
	zip, err := gzip.NewReader(bufio.NewReaderSize(f, 1<<20))
	if err != nil {
		return err
	}
	in := tar.NewReader(zip)
	// Links are made last, so that nothing is written through one.
	links := map[string]string{}
	for {
		head, err := in.Next()
		if errors.Is(err, io.EOF) {
			break
		}
		if err == nil {
			err = context.Cause(ctx)
		}
		if err != nil {
			return err
		}
		first, rest, _ := strings.Cut(head.Name, "/")
		root := into[first]
		local := filepath.FromSlash(rest)
		if root == "" || rest != "" && !filepath.IsLocal(local) {
			return refusedf("the chat's files hold a name that can't be used here: %q", head.Name)
		}
		at := filepath.Join(root, local)
		switch head.Typeflag {
		case tar.TypeDir:
			if err := os.MkdirAll(at, 0o700); err != nil {
				return err
			}
			if err := os.Chmod(at, fs.FileMode(head.Mode).Perm()|0o700); err != nil {
				return err
			}
		case tar.TypeSymlink:
			links[at] = head.Linkname
		case tar.TypeReg:
			if err := unpackFile(at, head, in); err != nil {
				return err
			}
		}
	}
	for at, to := range links {
		if err := os.MkdirAll(filepath.Dir(at), 0o700); err != nil {
			return err
		}
		if err := os.Symlink(filepath.FromSlash(to), at); err != nil {
			return err
		}
	}
	return nil
}

func unpackFile(at string, head *tar.Header, in io.Reader) error {
	if err := os.MkdirAll(filepath.Dir(at), 0o700); err != nil {
		return err
	}
	f, err := os.OpenFile(at, os.O_CREATE|os.O_EXCL|os.O_WRONLY, fs.FileMode(head.Mode).Perm()|0o600)
	if err != nil {
		return err
	}
	_, err = io.Copy(f, in)
	if closeErr := f.Close(); err == nil {
		err = closeErr
	}
	if err == nil {
		err = os.Chtimes(at, head.ModTime, head.ModTime)
	}
	return err
}
