// SQLite schema. The DDL is idempotent, with small additive migrations for
// fields introduced after an existing session database was created.
package db

import (
	"database/sql"
	"fmt"
	"strings"
)

const (
	globalSchemaVersion  = 2
	sessionSchemaVersion = 2
)

func schemaVersion(db *sql.DB) (int, error) {
	var version int
	err := db.QueryRow(`PRAGMA user_version`).Scan(&version)
	return version, err
}

func setSchemaVersion(db *sql.DB, version int) error {
	_, err := db.Exec(fmt.Sprintf(`PRAGMA user_version = %d`, version))
	return err
}

func InitGlobalDB(db *sql.DB) error {
	version, err := schemaVersion(db)
	if err != nil {
		return err
	}
	if version >= globalSchemaVersion {
		return nil
	}
	_, err = db.Exec(`
		CREATE TABLE IF NOT EXISTS projects (
			id TEXT PRIMARY KEY,
			name TEXT NOT NULL,
			dir TEXT NOT NULL UNIQUE,
			created_at INTEGER NOT NULL,
			updated_at INTEGER NOT NULL
		);

		CREATE TABLE IF NOT EXISTS sessions (
			id TEXT PRIMARY KEY,
			title TEXT NOT NULL,
			cwd TEXT NOT NULL,
			project_id TEXT,
			model_id TEXT NOT NULL,
			provider TEXT NOT NULL,
			message_count INTEGER NOT NULL DEFAULT 0,
			status TEXT NOT NULL DEFAULT 'idle',
			approval_mode TEXT NOT NULL DEFAULT 'plan-mode',
			thinking_level TEXT,
			pinned_at INTEGER,
			settled_at INTEGER,
			last_activity_at INTEGER,
			last_read_at INTEGER,
			created_at INTEGER NOT NULL,
			updated_at INTEGER NOT NULL,
			deleted_at INTEGER,
			worktree_path TEXT,
			worktree_branch TEXT,
			worktree_repo TEXT,
			box_path TEXT,
			box_source TEXT,
			box_name TEXT
		);

		CREATE INDEX IF NOT EXISTS idx_sessions_cwd ON sessions(cwd);
		CREATE INDEX IF NOT EXISTS idx_sessions_project_id ON sessions(project_id);
		CREATE INDEX IF NOT EXISTS idx_sessions_updated_at ON sessions(updated_at DESC);

		-- The list sorts pinned sessions first with an expression, so a plain
		-- (pinned_at, updated_at) index cannot serve its ORDER BY.
		CREATE INDEX IF NOT EXISTS idx_sessions_live_list
			ON sessions(pinned_at IS NULL, pinned_at DESC, updated_at DESC)
			WHERE deleted_at IS NULL;
		CREATE INDEX IF NOT EXISTS idx_sessions_deleted_sweep
			ON sessions(deleted_at) WHERE deleted_at IS NOT NULL;
		CREATE INDEX IF NOT EXISTS idx_sessions_settled_sweep
			ON sessions(settled_at, updated_at)
			WHERE deleted_at IS NULL AND pinned_at IS NULL;

		CREATE TABLE IF NOT EXISTS session_pull_requests (
			session_id TEXT NOT NULL,
			repo_owner TEXT NOT NULL,
			repo_name  TEXT NOT NULL,
			number     INTEGER NOT NULL,
			url        TEXT NOT NULL,
			source     TEXT NOT NULL,
			created_at INTEGER NOT NULL,
			PRIMARY KEY (session_id, repo_owner, repo_name, number)
		);
		CREATE INDEX IF NOT EXISTS idx_session_prs_pr
			ON session_pull_requests(repo_owner, repo_name, number);

		-- Automations: server-side schedules an agent created for its own
		-- session (console.automation.* tools). Global, not per-session: the
		-- scanner sweeps due rows across all sessions in one query, and
		-- schedules must survive server restarts independent of session DBs.
		CREATE TABLE IF NOT EXISTS automations (
			id TEXT PRIMARY KEY,
			session_id TEXT NOT NULL,
			prompt TEXT NOT NULL,
			kind TEXT NOT NULL CHECK (kind IN ('once', 'interval')),
			interval_seconds INTEGER,
			run_at INTEGER,
			next_run_at INTEGER NOT NULL,
			status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'done', 'error')),
			last_fired_at INTEGER,
			last_error TEXT,
			created_at INTEGER NOT NULL
		);
		CREATE INDEX IF NOT EXISTS idx_automations_due ON automations(status, next_run_at);
		CREATE INDEX IF NOT EXISTS idx_automations_session ON automations(session_id);
		CREATE UNIQUE INDEX IF NOT EXISTS idx_automations_one_active ON automations(session_id) WHERE status = 'active';

		-- Webhook subscriptions: generic external event triggers an agent
		-- creates for its own session (console.webhooks.*). Global so the
		-- public ingress route can match incoming events across all sessions
		-- and subscriptions survive server restarts.
		CREATE TABLE IF NOT EXISTS webhook_subscriptions (
			id TEXT PRIMARY KEY,
			session_id TEXT NOT NULL,
			topic TEXT NOT NULL,
			secret TEXT NOT NULL,
			filter_json TEXT NOT NULL DEFAULT '{}',
			prompt TEXT NOT NULL,
			once INTEGER NOT NULL DEFAULT 1,
			status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'done', 'expired', 'error')),
			expires_at INTEGER,
			last_fired_at INTEGER,
			fire_count INTEGER NOT NULL DEFAULT 0,
			last_error TEXT,
			created_at INTEGER NOT NULL
		);
		CREATE INDEX IF NOT EXISTS idx_webhook_subs_topic ON webhook_subscriptions(topic, status);
		CREATE INDEX IF NOT EXISTS idx_webhook_subs_session ON webhook_subscriptions(session_id);

		-- GitHub repo webhooks Console registered for linked PRs (one per repo),
		-- plus processed delivery keys so redeliveries never wake twice.
		CREATE TABLE IF NOT EXISTS github_repo_hooks (
			repo_owner TEXT NOT NULL,
			repo_name  TEXT NOT NULL,
			hook_id    INTEGER NOT NULL DEFAULT 0,
			secret     TEXT NOT NULL,
			url        TEXT NOT NULL DEFAULT '',
			status     TEXT NOT NULL,
			last_error TEXT,
			updated_at INTEGER NOT NULL,
			PRIMARY KEY (repo_owner, repo_name)
		);
		-- CI watches an agent started (github.ci.watch): one commit per row,
		-- deleted when the session is woken with the result.
		CREATE TABLE IF NOT EXISTS github_ci_watches (
			id         TEXT PRIMARY KEY,
			session_id TEXT NOT NULL,
			repo_owner TEXT NOT NULL,
			repo_name  TEXT NOT NULL,
			sha        TEXT NOT NULL,
			branch     TEXT NOT NULL DEFAULT '',
			created_at INTEGER NOT NULL
		);
		CREATE INDEX IF NOT EXISTS idx_ci_watches_sha ON github_ci_watches(repo_owner, repo_name, sha);
		CREATE TABLE IF NOT EXISTS github_webhook_deliveries (
			key        TEXT PRIMARY KEY,
			created_at INTEGER NOT NULL
		);

		CREATE TABLE IF NOT EXISTS usage_runs (
			id INTEGER PRIMARY KEY AUTOINCREMENT,
			created_at INTEGER NOT NULL,
			session_id TEXT NOT NULL,
			provider TEXT NOT NULL,
			model TEXT NOT NULL,
			turns INTEGER NOT NULL,
			input INTEGER NOT NULL,
			cache_read INTEGER NOT NULL,
			cache_write INTEGER NOT NULL,
			output INTEGER NOT NULL,
			cold_misses INTEGER NOT NULL,
			miss_turns INTEGER NOT NULL
		);
		CREATE INDEX IF NOT EXISTS idx_usage_runs_created ON usage_runs(created_at);

		CREATE TABLE IF NOT EXISTS model_favorites (
			provider TEXT NOT NULL,
			model_id TEXT NOT NULL,
			created_at INTEGER NOT NULL,
			PRIMARY KEY (provider, model_id)
		);

		-- Reusable prompts shown as chips. Global to the server; a project
		-- filter can be added later without changing the list shape.
		CREATE TABLE IF NOT EXISTS saved_prompts (
			id TEXT PRIMARY KEY,
			name TEXT NOT NULL,
			content TEXT NOT NULL,
			enabled INTEGER NOT NULL DEFAULT 1,
			created_at INTEGER NOT NULL,
			updated_at INTEGER NOT NULL,
			project_id TEXT
		);
		CREATE UNIQUE INDEX IF NOT EXISTS idx_saved_prompts_name
			ON saved_prompts(name COLLATE NOCASE);

		-- Composer drafts synced across devices, one per chat. The body is the
		-- console.v1.ChatDraft as protojson; updated_at is lifted out so the
		-- last-write-wins check does not need to parse it.
		CREATE TABLE IF NOT EXISTS chat_drafts (
			session_id TEXT PRIMARY KEY,
			body TEXT NOT NULL,
			updated_at INTEGER NOT NULL
		);

		CREATE TABLE IF NOT EXISTS session_layouts (
			session_id TEXT PRIMARY KEY,
			version INTEGER NOT NULL DEFAULT 1,
			layout_json TEXT NOT NULL,
			updated_at INTEGER NOT NULL
		);
		-- Layouts saved before they were removed with their chat.
		DELETE FROM session_layouts WHERE session_id NOT IN (SELECT id FROM sessions);

		CREATE TABLE IF NOT EXISTS file_comments (
			id TEXT PRIMARY KEY,
			project_id TEXT NOT NULL,
			path TEXT NOT NULL,
			side INTEGER NOT NULL,
			start_line INTEGER NOT NULL,
			end_line INTEGER NOT NULL,
			text TEXT NOT NULL,
			snippet TEXT NOT NULL DEFAULT '',
			created_at INTEGER NOT NULL,
			updated_at INTEGER NOT NULL
		);
		CREATE INDEX IF NOT EXISTS idx_file_comments_project_path ON file_comments(project_id, path);

		CREATE TABLE IF NOT EXISTS auth_devices (
			id TEXT PRIMARY KEY,
			name TEXT NOT NULL,
			platform TEXT NOT NULL,
			token_id TEXT NOT NULL UNIQUE,
			token_hash TEXT NOT NULL,
			created_at INTEGER NOT NULL,
			last_seen_at INTEGER,
			revoked_at INTEGER,
			metadata_json TEXT NOT NULL DEFAULT '{}'
		);
		CREATE INDEX IF NOT EXISTS idx_auth_devices_active ON auth_devices(revoked_at, last_seen_at);

		-- Provider accounts: metadata for every stored OAuth login per
		-- provider plus the single active pointer that decides which
		-- credential runs use. Secrets stay in 0600 files under
		-- accounts/<provider>/<id>.json; this table holds display metadata
		-- and the active flag only.
		CREATE TABLE IF NOT EXISTS provider_accounts (
			id         TEXT PRIMARY KEY,
			provider   TEXT NOT NULL,
			identity   TEXT NOT NULL DEFAULT '',
			email      TEXT NOT NULL DEFAULT '',
			label      TEXT NOT NULL DEFAULT '',
			active     INTEGER NOT NULL DEFAULT 0,
			created_at INTEGER NOT NULL,
			updated_at INTEGER NOT NULL
		);
		CREATE INDEX IF NOT EXISTS idx_provider_accounts_provider
			ON provider_accounts(provider, created_at);
		-- The invariant is enforced by the DB, not by hope: at most one
		-- active account per provider. Zero active is legal (provider
		-- disabled until one is selected).
		CREATE UNIQUE INDEX IF NOT EXISTS idx_provider_accounts_one_active
			ON provider_accounts(provider) WHERE active = 1;

		CREATE TABLE IF NOT EXISTS auth_pairing_grants (
			id TEXT PRIMARY KEY,
			grant_hash TEXT NOT NULL UNIQUE,
			kind TEXT NOT NULL,
			creator_device_id TEXT,
			target_platform TEXT NOT NULL,
			target_name TEXT NOT NULL,
			created_at INTEGER NOT NULL,
			expires_at INTEGER NOT NULL,
			consumed_at INTEGER,
			revoked_at INTEGER
		);
		CREATE INDEX IF NOT EXISTS idx_auth_pairing_grants_expiry ON auth_pairing_grants(expires_at, consumed_at, revoked_at);
		CREATE INDEX IF NOT EXISTS idx_auth_pairing_grants_consumed ON auth_pairing_grants(consumed_at) WHERE consumed_at IS NOT NULL;

		-- dir is UNIQUE, so SQLite's autoindex already serves project lookups.
		DROP INDEX IF EXISTS idx_projects_dir;
	`)
	if err != nil {
		return err
	}
	// Databases created before prompt scoping need the column; fresh ones
	// already have it from the CREATE TABLE above.
	var promptProjectCount int
	if err := db.QueryRow(
		`SELECT COUNT(*) FROM pragma_table_info('saved_prompts') WHERE name = 'project_id'`,
	).Scan(&promptProjectCount); err != nil {
		return err
	}
	if promptProjectCount == 0 {
		if _, err := db.Exec(`ALTER TABLE saved_prompts ADD COLUMN project_id TEXT`); err != nil {
			return err
		}
	}
	if _, err := db.Exec(`CREATE INDEX IF NOT EXISTS idx_saved_prompts_project ON saved_prompts(project_id, created_at)`); err != nil {
		return err
	}
	// Additive migration for session DBs created before worktrees: add the
	// ownership columns when missing.
	for _, col := range []string{
		"worktree_path TEXT", "worktree_branch TEXT", "worktree_repo TEXT",
		"box_path TEXT", "box_source TEXT", "box_name TEXT",
		"thinking_level TEXT",
		"capabilities TEXT",
		"pinned_at INTEGER",
		"settled_at INTEGER",
		"last_activity_at INTEGER",
		"last_read_at INTEGER",
	} {
		name := col[:len(col)-len(" TEXT")]
		if strings.HasSuffix(col, " INTEGER") {
			name = col[:len(col)-len(" INTEGER")]
		}
		var count int
		if err := db.QueryRow(
			`SELECT COUNT(*) FROM pragma_table_info('sessions') WHERE name = ?`, name,
		).Scan(&count); err != nil || count > 0 {
			if err != nil {
				return err
			}
			continue
		}
		if _, err := db.Exec(`ALTER TABLE sessions ADD COLUMN ` + col); err != nil {
			return err
		}
	}
	if _, err := db.Exec(`UPDATE sessions SET approval_mode = 'plan-mode' WHERE approval_mode NOT IN ('plan-mode', 'full-access')`); err != nil {
		return err
	}
	return setSchemaVersion(db, globalSchemaVersion)
}

func InitSessionDB(db *sql.DB) error {
	version, err := schemaVersion(db)
	if err != nil {
		return err
	}
	if version >= sessionSchemaVersion {
		return nil
	}
	if version == 1 {
		// Databases from before the running-subagent index need only that
		// index; their schema and backfill are already current.
		if _, err := db.Exec(`CREATE INDEX IF NOT EXISTS idx_session_subagents_running
			ON session_subagents(created_at) WHERE status = 'running'`); err != nil {
			return err
		}
		return setSchemaVersion(db, sessionSchemaVersion)
	}
	_, err = db.Exec(`
		CREATE TABLE IF NOT EXISTS session_meta (
			id INTEGER PRIMARY KEY CHECK (id = 1),
			title TEXT NOT NULL,
			cwd TEXT NOT NULL,
			project_id TEXT,
			model_id TEXT NOT NULL,
			provider TEXT NOT NULL,
			approval_mode TEXT NOT NULL DEFAULT 'plan-mode',
			thinking_level TEXT,
			repaired INTEGER NOT NULL DEFAULT 0,
			created_at INTEGER NOT NULL,
			updated_at INTEGER NOT NULL
		);

		CREATE TABLE IF NOT EXISTS messages (
			id TEXT PRIMARY KEY,
			role TEXT NOT NULL,
			skeleton TEXT,
			text TEXT,
			split_state INTEGER NOT NULL DEFAULT 1,
			created_at INTEGER NOT NULL
		);

		CREATE INDEX IF NOT EXISTS idx_messages_created_at ON messages(created_at);

		-- Turn pagination walks user rows backwards to find turn boundaries.
		CREATE INDEX IF NOT EXISTS idx_messages_user ON messages(role) WHERE role = 'user';

		CREATE TABLE IF NOT EXISTS message_parts (
			message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
			slot INTEGER NOT NULL,
			kind TEXT NOT NULL,
			meta TEXT NOT NULL,
			body BLOB,
			PRIMARY KEY (message_id, slot)
		) WITHOUT ROWID;

		CREATE TABLE IF NOT EXISTS session_file_changes (
			path TEXT NOT NULL,
			turn_index INTEGER NOT NULL DEFAULT 0,
			user_message_id TEXT NOT NULL DEFAULT '',
			tool_call_id TEXT NOT NULL DEFAULT '',
			status TEXT NOT NULL,
			additions INTEGER NOT NULL DEFAULT 0,
			deletions INTEGER NOT NULL DEFAULT 0,
			diff_text TEXT,
			reviewed INTEGER NOT NULL DEFAULT 0,
			updated_at INTEGER NOT NULL,
			PRIMARY KEY (path, turn_index)
		);

		CREATE INDEX IF NOT EXISTS idx_session_file_changes_turn
			ON session_file_changes (turn_index, updated_at DESC);
		CREATE INDEX IF NOT EXISTS idx_session_file_changes_updated
			ON session_file_changes (updated_at DESC);

		CREATE TABLE IF NOT EXISTS session_suggestions (
			id INTEGER PRIMARY KEY CHECK (id = 1),
			items TEXT NOT NULL,
			created_at INTEGER NOT NULL
		);

		CREATE TABLE IF NOT EXISTS session_compaction (
			id INTEGER PRIMARY KEY CHECK (id = 1),
			covered INTEGER NOT NULL,
			signature TEXT NOT NULL,
			prefix TEXT NOT NULL,
			created_at INTEGER NOT NULL
		);

		CREATE TABLE IF NOT EXISTS session_prompt (
			id INTEGER PRIMARY KEY CHECK (id = 1),
			state TEXT NOT NULL,
			updated_at INTEGER NOT NULL
		);

		CREATE TABLE IF NOT EXISTS session_subagents (
			id TEXT PRIMARY KEY,
			parent_tool_call_id TEXT NOT NULL,
			name TEXT NOT NULL,
			role TEXT NOT NULL,
			prompt TEXT NOT NULL,
			current_turn INTEGER NOT NULL DEFAULT 0,
			status TEXT NOT NULL,
			summary TEXT,
			error TEXT,
			activities TEXT NOT NULL DEFAULT '[]',
			created_at INTEGER NOT NULL,
			updated_at INTEGER NOT NULL
		);

		CREATE INDEX IF NOT EXISTS idx_session_subagents_created_at ON session_subagents(created_at);
		CREATE INDEX IF NOT EXISTS idx_session_subagents_running
			ON session_subagents(created_at) WHERE status = 'running';

		CREATE TABLE IF NOT EXISTS session_queued_prompt (
			id INTEGER PRIMARY KEY CHECK (id = 1),
			queue_id TEXT NOT NULL,
			prompt TEXT NOT NULL,
			context_files TEXT,
			attachments TEXT,
			annotations TEXT,
			model_id TEXT,
			provider TEXT,
			approval_mode TEXT,
			created_at INTEGER NOT NULL
		);
	`)
	if err != nil {
		return err
	}
	// The session task list was removed; drop the table on databases that
	// still carry it. Harmless when it is already gone.
	if _, err := db.Exec(`DROP TABLE IF EXISTS session_todos`); err != nil {
		return err
	}

	rows, err := db.Query(`PRAGMA table_info(session_queued_prompt)`)
	if err != nil {
		return err
	}
	hasContextFiles := false
	hasAnnotations := false
	for rows.Next() {
		var cid int
		var name, columnType string
		var notNull, primaryKey int
		var defaultValue any
		if err := rows.Scan(&cid, &name, &columnType, &notNull, &defaultValue, &primaryKey); err != nil {
			rows.Close()
			return err
		}
		if name == "context_files" {
			hasContextFiles = true
		}
		if name == "annotations" {
			hasAnnotations = true
		}
	}
	if err := rows.Close(); err != nil {
		return err
	}
	if !hasContextFiles {
		if _, err = db.Exec(`ALTER TABLE session_queued_prompt ADD COLUMN context_files TEXT`); err != nil {
			return err
		}
	}
	if !hasAnnotations {
		if _, err = db.Exec(`ALTER TABLE session_queued_prompt ADD COLUMN annotations TEXT`); err != nil {
			return err
		}
	}

	// The queue holds any number of prompts, oldest first by seq. The old
	// single-row table is only a source for rows staged before the upgrade.
	if _, err = db.Exec(`
		CREATE TABLE IF NOT EXISTS session_queue (
			seq INTEGER PRIMARY KEY AUTOINCREMENT,
			queue_id TEXT NOT NULL UNIQUE,
			prompt TEXT NOT NULL,
			context_files TEXT,
			attachments TEXT,
			annotations TEXT,
			model_id TEXT,
			provider TEXT,
			approval_mode TEXT,
			source TEXT,
			source_provider TEXT,
			created_at INTEGER NOT NULL
		);
		INSERT OR IGNORE INTO session_queue
			(queue_id, prompt, context_files, attachments, annotations, model_id, provider, approval_mode, created_at)
			SELECT queue_id, prompt, context_files, attachments, annotations, model_id, provider, approval_mode, created_at
			FROM session_queued_prompt;
		DELETE FROM session_queued_prompt;
	`); err != nil {
		return err
	}

	// Additive migration for session DBs created before per-file review
	// tracking: add the reviewed column when missing.
	var reviewedCount int
	if err := db.QueryRow(
		`SELECT COUNT(*) FROM pragma_table_info('session_file_changes') WHERE name = 'reviewed'`,
	).Scan(&reviewedCount); err != nil {
		return err
	}
	if reviewedCount == 0 {
		if _, err := db.Exec(`ALTER TABLE session_file_changes ADD COLUMN reviewed INTEGER NOT NULL DEFAULT 0`); err != nil {
			return err
		}
	}

	// Additive migration: link file-change rows to the user message that
	// started their turn.
	var userMsgCount int
	if err := db.QueryRow(
		`SELECT COUNT(*) FROM pragma_table_info('session_file_changes') WHERE name = 'user_message_id'`,
	).Scan(&userMsgCount); err != nil {
		return err
	}
	if userMsgCount == 0 {
		if _, err := db.Exec(`ALTER TABLE session_file_changes ADD COLUMN user_message_id TEXT NOT NULL DEFAULT ''`); err != nil {
			return err
		}
	}

	// Additive migration: associate existing and future file-change rows with
	// the tool call that produced them.
	var toolCallIDCount int
	if err := db.QueryRow(
		`SELECT COUNT(*) FROM pragma_table_info('session_file_changes') WHERE name = 'tool_call_id'`,
	).Scan(&toolCallIDCount); err != nil {
		return err
	}
	if toolCallIDCount == 0 {
		if _, err := db.Exec(`ALTER TABLE session_file_changes ADD COLUMN tool_call_id TEXT NOT NULL DEFAULT ''`); err != nil {
			return err
		}
	}

	// Additive migration: add source to pre-existing session_queue rows.
	var queueSourceCount int
	if err := db.QueryRow(
		`SELECT COUNT(*) FROM pragma_table_info('session_queue') WHERE name = 'source'`,
	).Scan(&queueSourceCount); err != nil {
		return err
	}
	if queueSourceCount == 0 {
		if _, err := db.Exec(`ALTER TABLE session_queue ADD COLUMN source TEXT`); err != nil {
			return err
		}
	}

	// Additive migration: source_provider rides along with source.
	var queueSourceProviderCount int
	if err := db.QueryRow(
		`SELECT COUNT(*) FROM pragma_table_info('session_queue') WHERE name = 'source_provider'`,
	).Scan(&queueSourceProviderCount); err != nil {
		return err
	}
	if queueSourceProviderCount == 0 {
		if _, err := db.Exec(`ALTER TABLE session_queue ADD COLUMN source_provider TEXT`); err != nil {
			return err
		}
	}

	// Additive migration: add thinking_level to pre-existing session_meta rows.
	var thinkingCount int
	if err := db.QueryRow(
		`SELECT COUNT(*) FROM pragma_table_info('session_meta') WHERE name = 'thinking_level'`,
	).Scan(&thinkingCount); err != nil {
		return err
	}
	if thinkingCount == 0 {
		if _, err := db.Exec(`ALTER TABLE session_meta ADD COLUMN thinking_level TEXT`); err != nil {
			return err
		}
	}

	// Only Plan and Full Access remain; legacy modes fall back to Plan.
	for _, stmt := range []string{
		`UPDATE session_meta SET approval_mode = 'plan-mode' WHERE approval_mode NOT IN ('plan-mode', 'full-access')`,
		`UPDATE session_queued_prompt SET approval_mode = 'plan-mode' WHERE approval_mode IS NOT NULL AND approval_mode NOT IN ('plan-mode', 'full-access')`,
	} {
		if _, err := db.Exec(stmt); err != nil {
			return err
		}
	}

	return setSchemaVersion(db, sessionSchemaVersion)
}
