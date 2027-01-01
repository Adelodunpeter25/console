// Writing a message: the message is split into a skeleton, searchable text and
// raw part bodies. Every path that stores a message goes through insertMessage,
// so stored messages have one shape.
package session

import (
	"database/sql"
	"log/slog"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/msgparts"
)

const splitDone = 1

// insertMessage stores one message. Image bodies go to the session's image
// store (images may be nil, which keeps them in the database). With ignore it
// behaves like INSERT OR IGNORE and reports whether a row was actually added.
// A message that cannot be split is stored whole: its JSON becomes its own
// skeleton, with no parts to refill.
func insertMessage(tx *sql.Tx, images *imageStore, ignore bool, id, role, content string, createdAt int64) (bool, error) {
	var (
		skeleton any
		text     any
		parts    []msgparts.Part
	)
	res, err := msgparts.Split([]byte(content))
	if err != nil {
		slog.Warn("message stored whole: nothing could be split out of it", "message", id, "error", err)
		skeleton, text, parts = content, "", nil
	} else {
		skeleton, text, parts = string(res.Skeleton), res.Text, images.externalize(res.Parts)
	}

	verb := "INSERT"
	if ignore {
		verb = "INSERT OR IGNORE"
	}
	r, err := tx.Exec(verb+` INTO messages (id, role, created_at, skeleton, text, split_state) VALUES (?, ?, ?, ?, ?, ?)`,
		id, role, createdAt, skeleton, text, splitDone)
	if err != nil {
		return false, err
	}
	if n, _ := r.RowsAffected(); n == 0 {
		return false, nil
	}
	if err := insertParts(tx, id, parts); err != nil {
		return false, err
	}
	return true, nil
}

// insertParts stores a message's extracted bodies.
func insertParts(tx *sql.Tx, id string, parts []msgparts.Part) error {
	if len(parts) == 0 {
		return nil
	}
	stmt, err := tx.Prepare(`INSERT INTO message_parts (message_id, slot, kind, meta, body) VALUES (?, ?, ?, ?, ?)`)
	if err != nil {
		return err
	}
	defer stmt.Close()
	for _, p := range parts {
		meta, err := json.Marshal(p.Meta)
		if err != nil {
			return err
		}
		if _, err := stmt.Exec(id, p.Slot, p.Kind, string(meta), p.Body); err != nil {
			return err
		}
	}
	return nil
}
