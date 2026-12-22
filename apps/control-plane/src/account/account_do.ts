import { DurableObject } from "cloudflare:workers";
import { randomToken, sha256Hex } from "../http.ts";
import { hashPassword, verifyPassword } from "./password.ts";

var SESSION_TTL_MS = 30 * 24 * 3600 * 1000;
/** Last-used stamps are written at most this often per session. Auth runs on
 * every call, so stamping every time would put two writes on the hot path. */
var LAST_USED_WRITE_MS = 5 * 60 * 1000;

export type ServerRow = {
	id: string;
	name: string;
	platform: string;
	version: string;
	node_id: string;
	public_url: string;
	created_at: number;
	last_heartbeat_at: number | null;
	revoked_at: number | null;
};

export type PendingEnrollment = {
	id: string;
	machine_name: string;
	platform: string;
	ip: string;
	check_code: string;
	created_at: number;
	expires_at: number;
};

var SERVER_COLS = "id, name, platform, version, node_id, public_url, created_at, last_heartbeat_at, revoked_at";
var SERVER_ADDRESS_COLS = "id, node_id, public_url";
var REQUEST_TTL_MS = 10 * 60 * 1000;
var HEARTBEAT_WRITE_MS = 10 * 60 * 1000;

export type Profile = {
	id: string;
	email: string;
	display_name: string;
	created_at: number;
};

/** One signed-in device: a session the account can name, list and revoke. */
export type DeviceRow = {
	id: string;
	name: string;
	platform: string;
	user_agent: string;
	created_at: number;
	last_used_at: number;
	expires_at: number;
	current: boolean;
};

/** One instance per account id. */
export class Account extends DurableObject {
	constructor(ctx: DurableObjectState, env: Cloudflare.Env) {
		super(ctx, env);
		ctx.storage.sql.exec(`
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
			CREATE TABLE IF NOT EXISTS enroll_requests (
				id TEXT PRIMARY KEY, poll_hash TEXT NOT NULL, secret_hash TEXT NOT NULL, machine_name TEXT NOT NULL,
				platform TEXT NOT NULL, ip TEXT NOT NULL, check_code TEXT NOT NULL, created_at INTEGER NOT NULL,
				expires_at INTEGER NOT NULL, status TEXT NOT NULL DEFAULT 'pending', server_id TEXT
			);`);
		// Pre-column installs: add the relay binding columns once tables exist.
		// Sessions gain a device link and a last-used stamp exactly once.
		const scols = this.ctx.storage.sql.exec<{ name: string }>("PRAGMA table_info(auth_sessions)").toArray().map((r) => r.name);
		if (!scols.includes("device_id")) this.ctx.storage.sql.exec("ALTER TABLE auth_sessions ADD COLUMN device_id TEXT NOT NULL DEFAULT ''");
		if (!scols.includes("last_used_at")) this.ctx.storage.sql.exec("ALTER TABLE auth_sessions ADD COLUMN last_used_at INTEGER NOT NULL DEFAULT 0");
		const cols = this.ctx.storage.sql.exec<{ name: string }>("PRAGMA table_info(servers)").toArray().map((r) => r.name);
		if (!cols.includes("relay_name")) this.ctx.storage.sql.exec("ALTER TABLE servers ADD COLUMN relay_name TEXT NOT NULL DEFAULT ''");
		if (!cols.includes("relay_token_hash")) this.ctx.storage.sql.exec("ALTER TABLE servers ADD COLUMN relay_token_hash TEXT NOT NULL DEFAULT ''");
		if (!cols.includes("share_internet")) this.ctx.storage.sql.exec("ALTER TABLE servers ADD COLUMN share_internet INTEGER NOT NULL DEFAULT 0");
	}

	private profile(): Profile | undefined {
		return this.ctx.storage.sql
			.exec<Profile>("SELECT id, email, display_name, created_at FROM accounts LIMIT 1")
			.toArray()[0];
	}

	async create(id: string, email: string, password: string, displayName: string): Promise<Profile> {
		const now = Date.now();
		const hash = await hashPassword(password);
		this.ctx.storage.sql.exec(
			"INSERT INTO accounts (id, email, password_hash, display_name, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
			id, email, hash, displayName, now, now,
		);
		return this.profile()!;
	}

	/** Returns a session token ("<accountId>.<secret>") or null on a wrong password. */
	async login(password: string, userAgent: string, deviceName = "", devicePlatform = "", knownDeviceId = ""): Promise<{ token: string; expires_at: number; account: Profile; device_id: string } | null> {
		const row = this.ctx.storage.sql.exec<{ id: string; password_hash: string }>("SELECT id, password_hash FROM accounts LIMIT 1").toArray()[0];
		if (!row || !(await verifyPassword(password, row.password_hash))) return null;
		const secret = randomToken();
		const now = Date.now();
		const expires = now + SESSION_TTL_MS;
		const sid = crypto.randomUUID();
		// The app sends back the id it was last given, so a re-login keeps the entry and its name.
		const deviceId = /^[A-Za-z0-9-]{8,64}$/.test(knownDeviceId) ? knownDeviceId : crypto.randomUUID();
		const cleanName = deviceName.trim().slice(0, 80) || "This device";
		const cleanPlatform = devicePlatform.trim().slice(0, 40);
		this.ctx.storage.sql.exec("UPDATE auth_sessions SET revoked_at = ? WHERE device_id = ? AND revoked_at IS NULL", now, deviceId);
		this.ctx.storage.sql.exec(
			"INSERT INTO auth_sessions (id, secret_hash, user_agent, created_at, expires_at, device_id, last_used_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
			sid, await sha256Hex(secret), userAgent.slice(0, 200), now, expires, deviceId, now,
		);
		this.ctx.storage.sql.exec(
			`INSERT INTO devices (id, name, platform, created_at, last_used_at) VALUES (?, ?, ?, ?, ?)
			 ON CONFLICT(id) DO UPDATE SET platform = excluded.platform, last_used_at = excluded.last_used_at, revoked_at = NULL`,
			deviceId, cleanName, cleanPlatform, now, now,
		);
		return { token: `${row.id}.${sid}.${secret}`, expires_at: expires, account: this.profile()!, device_id: deviceId };
	}

	async authenticate(sessionId: string, secret: string): Promise<Profile | null> {
		const row = this.ctx.storage.sql
			.exec<{ secret_hash: string; expires_at: number; revoked_at: number | null; device_id: string; last_used_at: number }>(
				"SELECT secret_hash, expires_at, revoked_at, device_id, last_used_at FROM auth_sessions WHERE id = ?", sessionId)
			.toArray()[0];
		if (!row || row.revoked_at || row.expires_at < Date.now()) return null;
		if (row.secret_hash !== (await sha256Hex(secret))) return null;
		const now = Date.now();
		if (now - (row.last_used_at ?? 0) >= LAST_USED_WRITE_MS) {
			this.ctx.storage.sql.exec("UPDATE auth_sessions SET last_used_at = ? WHERE id = ?", now, sessionId);
			if (row.device_id) {
				this.ctx.storage.sql.exec("UPDATE devices SET last_used_at = ? WHERE id = ?", now, row.device_id);
			}
		}
		return this.profile() ?? null;
	}

	revoke(sessionId: string): void {
		this.ctx.storage.sql.exec("UPDATE auth_sessions SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL", Date.now(), sessionId);
	}

	/** Signed-in devices, newest sign-in last. Current is flagged for the UI. */
	listDevices(currentSessionId: string): DeviceRow[] {
		const rows = this.ctx.storage.sql
			.exec<{ id: string; name: string; platform: string; user_agent: string; created_at: number; last_used_at: number; expires_at: number; device_id: string }>(
				`SELECT s.id, s.user_agent, s.created_at, s.expires_at,
					COALESCE(d.name, '') AS name, COALESCE(d.platform, '') AS platform,
					COALESCE(d.last_used_at, s.last_used_at) AS last_used_at,
					COALESCE(d.id, '') AS device_id
				 FROM auth_sessions s LEFT JOIN devices d ON d.id = s.device_id
				 WHERE s.revoked_at IS NULL AND s.expires_at > ? ORDER BY s.created_at`, Date.now())
			.toArray();
		return rows.map((r) => ({
			id: r.device_id || r.id,
			name: r.name || "This device",
			platform: r.platform,
			user_agent: r.user_agent,
			created_at: r.created_at,
			last_used_at: r.last_used_at,
			expires_at: r.expires_at,
			current: r.id === currentSessionId,
		}));
	}

	/** Revokes one device's session. The legacy bare session id also works. */
	revokeDevice(deviceId: string): boolean {
		const now = Date.now();
		const byDevice = this.ctx.storage.sql.exec(
			"UPDATE auth_sessions SET revoked_at = ? WHERE device_id = ? AND revoked_at IS NULL", now, deviceId);
		const bySession = byDevice.rowsWritten > 0 ? byDevice : this.ctx.storage.sql.exec(
			"UPDATE auth_sessions SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL", now, deviceId);
		if (bySession.rowsWritten === 0) return false;
		this.ctx.storage.sql.exec("UPDATE devices SET revoked_at = ? WHERE id = ?", now, deviceId);
		return true;
	}

	renameDevice(deviceId: string, name: string): boolean {
		return this.ctx.storage.sql.exec("UPDATE devices SET name = ? WHERE id = ?", name, deviceId).rowsWritten > 0;
	}

	/** Signs out every device except the caller's own session. */
	revokeOtherDevices(currentSessionId: string): number {
		const r = this.ctx.storage.sql.exec(
			"UPDATE auth_sessions SET revoked_at = ? WHERE id != ? AND revoked_at IS NULL", Date.now(), currentSessionId);
		return r.rowsWritten;
	}

	rename(displayName: string): Profile {
		this.ctx.storage.sql.exec("UPDATE accounts SET display_name = ?, updated_at = ?", displayName, Date.now());
		return this.profile()!;
	}

	private accountRow() {
		return this.ctx.storage.sql.exec<{ token_version: number }>("SELECT token_version FROM accounts LIMIT 1").toArray()[0];
	}

	getProfile(): Profile | null {
		return this.profile() ?? null;
	}

	tokenVersion(): number {
		return this.accountRow()?.token_version ?? 1;
	}

	/** Creates the server record. `secretHash` is the sha256 of a secret the server generated itself. */
	/** The relay identity a server registered, once it claims one. */
	relayIdentity(serverId: string): { relay_name: string; relay_token_hash: string } | undefined {
		return this.ctx.storage.sql
			.exec<{ relay_name: string; relay_token_hash: string }>(
				"SELECT relay_name, relay_token_hash FROM servers WHERE id = ?", serverId)
			.toArray()[0];
	}

	/** Records a server's relay claim. The token arrives already hashed. */
	bindRelay(serverId: string, name: string, tokenHash: string): void {
		this.ctx.storage.sql.exec(
			"UPDATE servers SET relay_name = ?, relay_token_hash = ? WHERE id = ?",
			name, tokenHash, serverId);
	}

	/** Clears a dead relay claim, e.g. after the tunnel lost its name. */
	unbindRelay(serverId: string): void {
		this.ctx.storage.sql.exec(
			"UPDATE servers SET relay_name = '', relay_token_hash = '' WHERE id = ?",
			serverId);
	}

	createServer(name: string, platform: string, secretHash: string): string {
		const id = crypto.randomUUID().replaceAll("-", "").slice(0, 12);
		this.ctx.storage.sql.exec(
			"INSERT INTO servers (id, name, secret_hash, platform, created_at) VALUES (?, ?, ?, ?, ?)",
			id, name, secretHash, platform, Date.now(),
		);
		return id;
	}

	listServers(): ServerRow[] {
		return this.ctx.storage.sql.exec<ServerRow>(`SELECT ${SERVER_COLS} FROM servers WHERE revoked_at IS NULL ORDER BY created_at`).toArray();
	}

	/** Startup only: id plus addresses, so the app can mint tokens at once. */
	listServerAddresses(): { id: string; node_id: string; public_url: string }[] {
		return this.ctx.storage.sql.exec<{ id: string; node_id: string; public_url: string }>(`SELECT ${SERVER_ADDRESS_COLS} FROM servers WHERE revoked_at IS NULL ORDER BY created_at`).toArray();
	}

	getServer(id: string): ServerRow | undefined {
		return this.ctx.storage.sql.exec<ServerRow>(`SELECT ${SERVER_COLS} FROM servers WHERE id = ?`, id).toArray()[0];
	}

	renameServer(id: string, name: string): boolean {
		return this.ctx.storage.sql.exec("UPDATE servers SET name = ? WHERE id = ? AND revoked_at IS NULL", name, id).rowsWritten > 0;
	}

	/** Marks the server revoked and bumps token_version so tokens already issued stop being accepted. */
	revokeServer(id: string): boolean {
		const r = this.ctx.storage.sql.exec("UPDATE servers SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL", Date.now(), id);
		if (r.rowsWritten === 0) return false;
		this.ctx.storage.sql.exec("UPDATE accounts SET token_version = token_version + 1");
		return true;
	}

	/** Verifies a server secret without touching any heartbeat state. */
	async verifyServer(id: string, secret: string): Promise<boolean> {
		const row = this.ctx.storage.sql
			.exec<{ secret_hash: string; revoked_at: number | null }>(
				"SELECT secret_hash, revoked_at FROM servers WHERE id = ?", id)
			.toArray()[0];
		return !!row && !row.revoked_at && row.secret_hash === (await sha256Hex(secret));
	}

	async heartbeat(id: string, secret: string, info: { name: string; node_id: string; public_url: string; version: string; share_internet: boolean }) {
		const row = this.ctx.storage.sql
			.exec<{ secret_hash: string; revoked_at: number | null; name: string; last_heartbeat_at: number | null; node_id: string; public_url: string; version: string; share_internet: number }>(
				"SELECT secret_hash, revoked_at, name, last_heartbeat_at, node_id, public_url, version, share_internet FROM servers WHERE id = ?", id)
			.toArray()[0];
		if (!row || row.secret_hash !== (await sha256Hex(secret))) return null;
		const now = Date.now();
		const changed = row.node_id !== info.node_id || row.public_url !== info.public_url || row.version !== info.version || !!row.share_internet !== info.share_internet;
		if (!row.revoked_at && (changed || !row.last_heartbeat_at || now - row.last_heartbeat_at >= HEARTBEAT_WRITE_MS)) {
			this.ctx.storage.sql.exec(
				"UPDATE servers SET last_heartbeat_at = ?, node_id = ?, public_url = ?, version = ?, share_internet = ? WHERE id = ?",
				now, info.node_id, info.public_url, info.version, info.share_internet ? 1 : 0, id,
			);
		}
		return { revoked: !!row.revoked_at, name: row.name, token_version: this.tokenVersion(), peers: row.revoked_at ? [] : this.peersOf(id) };
	}

	/** The account's other live servers that can be dialled over iroh. */
	private peersOf(serverId: string) {
		return this.ctx.storage.sql
			.exec<{ id: string; name: string; node_id: string; share_internet: number }>(
				"SELECT id, name, node_id, share_internet FROM servers WHERE revoked_at IS NULL AND node_id != '' AND id != ? ORDER BY created_at", serverId)
			.toArray()
			.map((p) => ({ ...p, share_internet: !!p.share_internet }));
	}

	/** An email-based enrollment request from a machine. Returns the polling token and the check code both sides display. */
	async requestEnrollment(machineName: string, platform: string, ip: string, secretHash: string) {
		this.ctx.storage.sql.exec("DELETE FROM enroll_requests WHERE expires_at < ?", Date.now() - REQUEST_TTL_MS);
		const id = crypto.randomUUID().slice(0, 8);
		const secret = randomToken(16);
		const check = String(crypto.getRandomValues(new Uint32Array(1))[0]! % 10000).padStart(4, "0");
		const now = Date.now();
		this.ctx.storage.sql.exec(
			"INSERT INTO enroll_requests (id, poll_hash, secret_hash, machine_name, platform, ip, check_code, created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
			id, await sha256Hex(secret), secretHash, machineName, platform, ip, check, now, now + REQUEST_TTL_MS,
		);
		return { id, secret, check_code: check, expires_at: now + REQUEST_TTL_MS };
	}

	pendingEnrollments(): PendingEnrollment[] {
		return this.ctx.storage.sql
			.exec<PendingEnrollment>("SELECT id, machine_name, platform, ip, check_code, created_at, expires_at FROM enroll_requests WHERE status = 'pending' AND expires_at > ? ORDER BY created_at", Date.now())
			.toArray();
	}

	/** Approving creates the server. Returns the new server, or null if the request is not pending. */
	resolveEnrollment(id: string, approve: boolean, nameOverride: string): { server_id: string } | { rejected: true } | null {
		const r = this.ctx.storage.sql
			.exec<{ machine_name: string; platform: string; secret_hash: string }>("SELECT machine_name, platform, secret_hash FROM enroll_requests WHERE id = ? AND status = 'pending' AND expires_at > ?", id, Date.now())
			.toArray()[0];
		if (!r) return null;
		if (!approve) {
			this.ctx.storage.sql.exec("UPDATE enroll_requests SET status = 'rejected' WHERE id = ?", id);
			return { rejected: true };
		}
		const serverId = this.createServer(nameOverride || r.machine_name, r.platform, r.secret_hash);
		this.ctx.storage.sql.exec("UPDATE enroll_requests SET status = 'approved', server_id = ? WHERE id = ?", serverId, id);
		return { server_id: serverId };
	}

	async enrollmentStatus(id: string, secret: string): Promise<{ status: string; server_id?: string } | null> {
		const r = this.ctx.storage.sql
			.exec<{ poll_hash: string; status: string; server_id: string | null; expires_at: number }>("SELECT poll_hash, status, server_id, expires_at FROM enroll_requests WHERE id = ?", id)
			.toArray()[0];
		if (!r || r.poll_hash !== (await sha256Hex(secret))) return null;
		if (r.status === "pending" && r.expires_at < Date.now()) return { status: "expired" };
		return r.server_id ? { status: r.status, server_id: r.server_id } : { status: r.status };
	}
}
