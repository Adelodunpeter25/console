package session

import "os"

// imagesFor is the image store for one session. projectID is "" for a scratch
// session. It returns nil when the database is in memory.
func (s *Service) imagesFor(sessionID, projectID string) *imageStore {
	return newImageStore(s.manager.StorageDir(), projectID, sessionID)
}

// StoreImage copies rendered-image bytes into the session's store by content
// hash and returns the ref clients fetch them by. Empty when the session has
// no store (in-memory); the caller then falls back to the workspace path.
func (s *Service) StoreImage(sessionID string, body []byte) (string, error) {
	projectID, _, err := s.projectIDBySession(sessionID)
	if err != nil {
		return "", err
	}
	st := s.imagesFor(sessionID, projectID)
	if st == nil {
		return "", nil
	}
	return st.put(body)
}

// CopyImagesInto re-stores the source session's images in the destination
// store, so a forked history's refs (attachments and visual cards alike)
// resolve in the copy. Files that cannot be read are skipped: cards keep their
// workspace path as a fallback. One that cannot be written is an error, since the
// copied messages only hold its ref.
func (s *Service) CopyImagesInto(srcID, dstID string) error {
	srcProject, _, err := s.projectIDBySession(srcID)
	if err != nil {
		return err
	}
	dstProject, _, err := s.projectIDBySession(dstID)
	if err != nil {
		return err
	}
	src := s.imagesFor(srcID, srcProject)
	dst := s.imagesFor(dstID, dstProject)
	if src == nil || dst == nil {
		return nil
	}
	entries, err := os.ReadDir(src.dir)
	if err != nil {
		return nil
	}
	for _, e := range entries {
		if e.IsDir() || !validRef(e.Name()) {
			continue
		}
		body, getErr := src.get(e.Name())
		if getErr != nil {
			continue
		}
		if _, err := dst.put(body); err != nil {
			return err
		}
	}
	return nil
}
