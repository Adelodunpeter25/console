const VERSION = 6;

/** Creates and migrates the account tables. Skipped on wake once the version is stored. */
export function migrate(storage: DurableObjectStorage): void {
	if (storage.kv.get<number>("schema") === VERSION) return;
	const sql = storage.sql;
	sql.exec(`
		CREATE TABLE IF NOT EXISTS accounts (
			id TEXT PRIMARY KEY, email TEXT NOT NULL UNIQUE, password_hash TEXT NOT NULL,
			display_name TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
			token_version INTEGER NOT NULL DEFAULT 1
		);
		CREATE TABLE IF NOT EXISTS auth_sessions (
			id TEXT PRIMARY KEY, secret_hash TEXT NOT NULL, user_agent TEXT NOT NULL DEFAULT '',
			created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, revoked_at INTEGER
		);
		CREATE TABLE IF NOT EXISTS servers (
			id TEXT PRIMARY KEY, name TEXT NOT NULL, secret_hash TEXT NOT NULL, platform TEXT NOT NULL DEFAULT '',
			version TEXT NOT NULL DEFAULT '', node_id TEXT NOT NULL DEFAULT '', public_url TEXT NOT NULL DEFAULT '',
			created_at INTEGER NOT NULL, last_heartbeat_at INTEGER, revoked_at INTEGER
		);
		CREATE TABLE IF NOT EXISTS devices (
			id TEXT PRIMARY KEY, name TEXT NOT NULL DEFAULT '', platform TEXT NOT NULL DEFAULT '',
			created_at INTEGER NOT NULL, last_used_at INTEGER NOT NULL, revoked_at INTEGER
		);
		CREATE TABLE IF NOT EXISTS skills (
			name_key TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', content TEXT NOT NULL,
			checksum TEXT NOT NULL, version INTEGER NOT NULL, updated_at INTEGER NOT NULL,
			updated_by TEXT NOT NULL DEFAULT '', deleted_at INTEGER
		);
		CREATE TABLE IF NOT EXISTS skill_servers (
			server_id TEXT PRIMARY KEY, applied TEXT NOT NULL DEFAULT '{}', synced_at INTEGER NOT NULL
		);
		CREATE TABLE IF NOT EXISTS prompts (
			id TEXT PRIMARY KEY, name TEXT NOT NULL, content TEXT NOT NULL, enabled INTEGER NOT NULL,
			version INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
			updated_by TEXT NOT NULL DEFAULT '', deleted_at INTEGER
		);
		CREATE TABLE IF NOT EXISTS prompt_servers (
			server_id TEXT PRIMARY KEY, applied TEXT NOT NULL DEFAULT '{}', synced_at INTEGER NOT NULL
		);
		CREATE TABLE IF NOT EXISTS enroll_requests (
			id TEXT PRIMARY KEY, poll_hash TEXT NOT NULL, secret_hash TEXT NOT NULL, machine_name TEXT NOT NULL,
			platform TEXT NOT NULL, ip TEXT NOT NULL, check_code TEXT NOT NULL, created_at INTEGER NOT NULL,
			expires_at INTEGER NOT NULL, status TEXT NOT NULL DEFAULT 'pending', server_id TEXT
		);
		CREATE TABLE IF NOT EXISTS shares (
			token_hash TEXT PRIMARY KEY, slug TEXT NOT NULL, title TEXT NOT NULL, kind TEXT NOT NULL,
			content_type TEXT NOT NULL, content BLOB NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
		);`);
	const addColumn = (table: string, column: string, type: string) => {
		const columns = sql.exec<{ name: string }>(`PRAGMA table_info(${table})`).toArray();
		if (!columns.some((c) => c.name === column))
			sql.exec(`ALTER TABLE ${table} ADD COLUMN ${column} ${type}`);
	};
	addColumn("auth_sessions", "device_id", "TEXT NOT NULL DEFAULT ''");
	addColumn("auth_sessions", "last_used_at", "INTEGER NOT NULL DEFAULT 0");
	addColumn("servers", "relay_name", "TEXT NOT NULL DEFAULT ''");
	addColumn("servers", "share_internet", "INTEGER NOT NULL DEFAULT 0");
	addColumn("servers", "remote_work", "INTEGER NOT NULL DEFAULT 0");
	addColumn("devices", "push_token", "TEXT NOT NULL DEFAULT ''");
	storage.kv.put("schema", VERSION);
}
