package utils

import (
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sync"
)

// Features that can be turned on and off while the server runs are saved in
// <storage>/features.json, by name: {"remoteServers": true}. They are read when
// they are used, so a change from another process needs no restart either.

var featuresMu sync.Mutex

func featuresPath(dir string) string { return filepath.Join(dir, "features.json") }

func loadFeatures(dir string) (map[string]json.RawMessage, error) {
	all := map[string]json.RawMessage{}
	raw, err := os.ReadFile(featuresPath(dir))
	if errors.Is(err, os.ErrNotExist) {
		return all, nil
	}
	if err == nil {
		err = json.Unmarshal(raw, &all)
	}
	if err != nil {
		return nil, fmt.Errorf("cannot read %s: %w", featuresPath(dir), err)
	}
	return all, nil
}

// Feature returns what was chosen for the feature called name on the server
// that keeps its data in dir. saved is false when nothing was. A choice that
// cannot be read counts as off.
func Feature(dir, name string) (on, saved bool) {
	all, err := loadFeatures(dir)
	if err != nil {
		return false, true
	}
	raw, saved := all[name]
	return saved && json.Unmarshal(raw, &on) == nil && on, saved
}

// FeatureOr is Feature with what applies until something is saved.
func FeatureOr(dir, name string, unsaved bool) bool {
	if on, saved := Feature(dir, name); saved {
		return on
	}
	return unsaved
}

// SetFeature saves the choice for one feature and leaves the others alone.
func SetFeature(dir, name string, on bool) error {
	featuresMu.Lock()
	defer featuresMu.Unlock()
	all, err := loadFeatures(dir)
	if err != nil {
		return err
	}
	if all == nil {
		all = map[string]json.RawMessage{}
	}
	all[name] = json.RawMessage(fmt.Sprint(on))
	return WriteJSON(featuresPath(dir), all)
}

// WriteJSON saves v at path, readable by this user only.
func WriteJSON(path string, v any) error {
	raw, err := json.MarshalIndent(v, "", "  ")
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return err
	}
	// Renamed into place, so the running server never reads half a file that
	// the command line is writing.
	tmp, err := os.CreateTemp(filepath.Dir(path), ".tmp-*")
	if err != nil {
		return err
	}
	_, err = tmp.Write(raw)
	if closeErr := tmp.Close(); err == nil {
		err = closeErr
	}
	if err == nil {
		err = os.Rename(tmp.Name(), path)
	}
	if err != nil {
		_ = os.Remove(tmp.Name())
	}
	return err
}
