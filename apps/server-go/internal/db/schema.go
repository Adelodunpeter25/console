// SQLite schema. The DDL is idempotent, with small additive migrations for
// fields introduced after an existing session database was created.
package db

import (
	"database/sql"
	"fmt"
	"hash/crc32"
	"strings"
)

func InitGlobalDB(db *sql.DB) error {
	_, err := db.Exec(`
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
			snoozed_until INTEGER,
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
			box_name TEXT,
			-- Where a chat went to another server, and where it came from, as JSON.
			moved_to TEXT,
			moved_from TEXT,
			-- The session that started this one; NULL for a top-level chat.
			parent_session_id TEXT,
			temporary INTEGER NOT NULL DEFAULT 0,
			pilot INTEGER NOT NULL DEFAULT 0,
			-- Turns that reports started since the user's last message.
			auto_wakes INTEGER NOT NULL DEFAULT 0,
			-- Days without activity after which the chat settles by itself; NULL never.
			auto_settle_days INTEGER,
			-- When the user last took the chat back, which starts those days again.
			auto_settle_from INTEGER,
			-- What the sessions a pilot starts run on; NULL is the pilot's own model.
			session_provider TEXT,
			session_model_id TEXT
		);

		-- The projects of a pilot in the order they were added, its own folder first.
		CREATE TABLE IF NOT EXISTS pilot_projects (
			session_id TEXT NOT NULL,
			project_id TEXT NOT NULL,
			position   INTEGER NOT NULL,
			PRIMARY KEY (session_id, project_id)
		) WITHOUT ROWID;

		CREATE INDEX IF NOT EXISTS idx_sessions_cwd ON sessions(cwd);
		CREATE INDEX IF NOT EXISTS idx_sessions_project_id ON sessions(project_id);
		CREATE INDEX IF NOT EXISTS idx_sessions_updated_at ON sessions(updated_at DESC);

		CREATE INDEX IF NOT EXISTS idx_sessions_deleted_sweep
			ON sessions(deleted_at) WHERE deleted_at IS NOT NULL;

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

		-- One row per run of a session that another one started, so its result
		-- reaches the parent even after a restart. A message from one pilot to
		-- another has a row too, queued until it is read. state is running, waiting
		-- (for the user), finished, failed, stopped or interrupted; started_by is
		-- parent or user. delivered_at is set once the parent has the summary.
		CREATE TABLE IF NOT EXISTS session_child_runs (
			run_id            TEXT PRIMARY KEY,
			child_session_id  TEXT NOT NULL,
			parent_session_id TEXT NOT NULL,
			started_by        TEXT NOT NULL,
			state             TEXT NOT NULL,
			summary           TEXT,
			started_at        INTEGER NOT NULL,
			ended_at          INTEGER,
			delivered_at      INTEGER
		);
		CREATE INDEX IF NOT EXISTS idx_child_runs_parent ON session_child_runs(parent_session_id, delivered_at);
		CREATE INDEX IF NOT EXISTS idx_child_runs_child ON session_child_runs(child_session_id, started_at);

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
		CREATE INDEX IF NOT EXISTS idx_usage_runs_session ON usage_runs(session_id);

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

		-- What each global prompt looked like when it last matched the account.
		-- It lives beside the prompts so a reset database is not mistaken for
		-- the user deleting everything.
		CREATE TABLE IF NOT EXISTS prompt_sync (
			prompt_id TEXT PRIMARY KEY,
			account_id TEXT NOT NULL,
			version INTEGER NOT NULL,
			checksum TEXT NOT NULL
		);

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
		"moved_to TEXT", "moved_from TEXT",
		"pinned_at INTEGER",
		"settled_at INTEGER",
		"snoozed_until INTEGER",
		"last_activity_at INTEGER",
		"last_read_at INTEGER",
		"parent_session_id TEXT",
		"temporary INTEGER NOT NULL DEFAULT 0",
		"pilot INTEGER NOT NULL DEFAULT 0",
		"auto_wakes INTEGER NOT NULL DEFAULT 0",
		"auto_settle_days INTEGER",
		"auto_settle_from INTEGER",
		"session_provider TEXT",
		"session_model_id TEXT",
	} {
		name, _, _ := strings.Cut(col, " ")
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
	// These indexes reference columns added by the migration above, so they
	// cannot be created in the initial batch on a pre-existing database.
	if _, err := db.Exec(`
		-- The list sorts pinned sessions first with an expression, so a plain
		-- (pinned_at, updated_at) index cannot serve its ORDER BY.
		CREATE INDEX IF NOT EXISTS idx_sessions_live_list
			ON sessions(pinned_at IS NULL, pinned_at DESC, updated_at DESC)
			WHERE deleted_at IS NULL;
		CREATE INDEX IF NOT EXISTS idx_sessions_settled_sweep
			ON sessions(settled_at, updated_at)
			WHERE deleted_at IS NULL AND pinned_at IS NULL;
		CREATE INDEX IF NOT EXISTS idx_sessions_snoozed_sweep
			ON sessions(snoozed_until)
			WHERE deleted_at IS NULL AND snoozed_until IS NOT NULL;
		CREATE INDEX IF NOT EXISTS idx_sessions_parent
			ON sessions(parent_session_id) WHERE parent_session_id IS NOT NULL;
	`); err != nil {
		return err
	}
	if _, err := db.Exec(`UPDATE sessions SET approval_mode = 'plan-mode' WHERE approval_mode NOT IN ('plan-mode', 'full-access')`); err != nil {
		return err
	}
	return nil
}

// sessionTables is the current shape of a session database. A column added to a
// table that may already exist also goes in sessionColumns.
const sessionTables = `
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
			created_at INTEGER NOT NULL,
			resume TEXT
		);

		CREATE TABLE IF NOT EXISTS session_prompt (
			id INTEGER PRIMARY KEY CHECK (id = 1),
			state TEXT NOT NULL,
			updated_at INTEGER NOT NULL
		);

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

		-- The queue holds any number of prompts, oldest first by seq. The old
		-- single-row table above is only a source for rows staged before the
		-- upgrade.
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
			client_message_id TEXT,
			sender_session_id TEXT,
			created_at INTEGER NOT NULL
		);

		-- Questions and Full Access requests that outlive the run that asked.
		-- kind is question or full_access; request and answer are JSON.
		CREATE TABLE IF NOT EXISTS session_questions (
			request_id TEXT PRIMARY KEY,
			kind TEXT NOT NULL,
			request TEXT NOT NULL,
			answer TEXT,
			created_at INTEGER NOT NULL,
			answered_at INTEGER
		);
`

// sessionColumns are the columns added after their table first shipped.
var sessionColumns = []struct{ table, name, decl string }{
	{"session_queued_prompt", "context_files", "TEXT"},
	{"session_queued_prompt", "annotations", "TEXT"},
	{"session_file_changes", "reviewed", "INTEGER NOT NULL DEFAULT 0"},
	{"session_file_changes", "user_message_id", "TEXT NOT NULL DEFAULT ''"},
	{"session_file_changes", "tool_call_id", "TEXT NOT NULL DEFAULT ''"},
	{"session_queue", "source", "TEXT"},
	{"session_queue", "source_provider", "TEXT"},
	{"session_queue", "client_message_id", "TEXT"},
	{"session_queue", "sender_session_id", "TEXT"},
	{"session_meta", "thinking_level", "TEXT"},
	{"session_compaction", "resume", "TEXT"},
}

// sessionUpgrades run once the tables and columns are in place.
const sessionUpgrades = `
		-- The session task list was removed; drop it where it still exists.
		DROP TABLE IF EXISTS session_todos;
		INSERT OR IGNORE INTO session_queue
			(queue_id, prompt, context_files, attachments, annotations, model_id, provider, approval_mode, created_at)
			SELECT queue_id, prompt, context_files, attachments, annotations, model_id, provider, approval_mode, created_at
			FROM session_queued_prompt;
		DELETE FROM session_queued_prompt;
		-- Only Plan and Full Access remain; legacy modes fall back to Plan.
		UPDATE session_meta SET approval_mode = 'plan-mode' WHERE approval_mode NOT IN ('plan-mode', 'full-access');
`

// sessionSchemaVersion is stored in a session database's user_version once it is
// up to date, so opening it again skips the setup. It is a checksum of the setup
// itself: any edit above changes it, and nobody has to remember to.
var sessionSchemaVersion = int32(crc32.ChecksumIEEE(fmt.Append(nil, sessionTables, sessionColumns, sessionUpgrades))>>1) | 1

func InitSessionDB(db *sql.DB) error {
	var version int32
	if err := db.QueryRow(`PRAGMA user_version`).Scan(&version); err != nil {
		return err
	}
	if version == sessionSchemaVersion {
		return nil
	}
	if _, err := db.Exec(sessionTables); err != nil {
		return err
	}
	for _, c := range sessionColumns {
		var count int
		if err := db.QueryRow(
			`SELECT COUNT(*) FROM pragma_table_info(?) WHERE name = ?`, c.table, c.name,
		).Scan(&count); err != nil {
			return err
		}
		if count > 0 {
			continue
		}
		if _, err := db.Exec(`ALTER TABLE ` + c.table + ` ADD COLUMN ` + c.name + ` ` + c.decl); err != nil {
			return err
		}
	}
	if _, err := db.Exec(sessionUpgrades); err != nil {
		return err
	}
	_, err := db.Exec(fmt.Sprintf(`PRAGMA user_version = %d`, sessionSchemaVersion))
	return err
}
