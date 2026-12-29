import { DurableObject } from "cloudflare:workers";
import { randomToken, sha256Hex } from "../../crypto.ts";
import { hashPassword, verifyPassword } from "../password.ts";
import { migrate } from "./schema.ts";

const SESSION_TTL_MS = 30 * 24 * 3600 * 1000;
/** Last-used stamps are written at most this often per session. Auth runs on
 * every call, so stamping every time would put two writes on the hot path. */
const LAST_USED_WRITE_MS = 5 * 60 * 1000;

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

export type LoginDevice = { userAgent: string; name: string; platform: string; knownId: string };

export class SessionStore extends DurableObject {
	constructor(ctx: DurableObjectState, env: Cloudflare.Env) {
		super(ctx, env);
		migrate(ctx.storage);
	}

	protected get sql() {
		return this.ctx.storage.sql;
	}

	protected profile(): Profile | undefined {
		return this.sql
			.exec<Profile>("SELECT id, email, display_name, created_at FROM accounts LIMIT 1")
			.toArray()[0];
	}

	async create(id: string, email: string, password: string, displayName: string): Promise<Profile> {
		const now = Date.now();
		const hash = await hashPassword(password);
		this.sql.exec(
			"INSERT INTO accounts (id, email, password_hash, display_name, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
			id,
			email,
			hash,
			displayName,
			now,
			now,
		);
		return this.profile()!;
	}

	/** Returns a session token ("<accountId>.<sessionId>.<secret>") or null on a wrong password. */
	async login(password: string, device: LoginDevice) {
		const row = this.sql
			.exec<{ id: string; password_hash: string }>("SELECT id, password_hash FROM accounts LIMIT 1")
			.toArray()[0];
		if (!row || !(await verifyPassword(password, row.password_hash))) return null;
		const secret = randomToken();
		const secretHash = await sha256Hex(secret);
		const now = Date.now();
		const expires = now + SESSION_TTL_MS;
		const sid = crypto.randomUUID();
		// The app sends back the id it was last given, so a re-login keeps the entry and its name.
		const deviceId = /^[A-Za-z0-9-]{8,64}$/.test(device.knownId)
			? device.knownId
			: crypto.randomUUID();
		this.sql.exec(
			"DELETE FROM auth_sessions WHERE expires_at < ? OR revoked_at IS NOT NULL OR device_id = ?",
			now,
			deviceId,
		);
		this.sql.exec(
			"INSERT INTO auth_sessions (id, secret_hash, user_agent, created_at, expires_at, device_id, last_used_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
			sid,
			secretHash,
			device.userAgent.slice(0, 200),
			now,
			expires,
			deviceId,
			now,
		);
		this.sql.exec(
			`INSERT INTO devices (id, name, platform, created_at, last_used_at) VALUES (?, ?, ?, ?, ?)
			 ON CONFLICT(id) DO UPDATE SET platform = excluded.platform, last_used_at = excluded.last_used_at, revoked_at = NULL`,
			deviceId,
			device.name.trim().slice(0, 80) || "This device",
			device.platform.trim().slice(0, 40),
			now,
			now,
		);
		return {
			token: `${row.id}.${sid}.${secret}`,
			expires_at: expires,
			account: this.profile()!,
			device_id: deviceId,
		};
	}

	/** Erases everything this account stores. False on a wrong password. */
	async erase(password: string): Promise<boolean> {
		const row = this.sql
			.exec<{ password_hash: string }>("SELECT password_hash FROM accounts LIMIT 1")
			.toArray()[0];
		if (!row || !(await verifyPassword(password, row.password_hash))) return false;
		await this.ctx.storage.deleteAll();
		return true;
	}

	async authenticate(sessionId: string, secret: string): Promise<Profile | null> {
		const hash = await sha256Hex(secret);
		const row = this.sql
			.exec<{
				secret_hash: string;
				expires_at: number;
				revoked_at: number | null;
				device_id: string;
				last_used_at: number;
			}>(
				"SELECT secret_hash, expires_at, revoked_at, device_id, last_used_at FROM auth_sessions WHERE id = ?",
				sessionId,
			)
			.toArray()[0];
		const now = Date.now();
		if (!row || row.revoked_at || row.expires_at < now || row.secret_hash !== hash) return null;
		if (now - row.last_used_at >= LAST_USED_WRITE_MS) {
			this.sql.exec("UPDATE auth_sessions SET last_used_at = ? WHERE id = ?", now, sessionId);
			if (row.device_id)
				this.sql.exec("UPDATE devices SET last_used_at = ? WHERE id = ?", now, row.device_id);
		}
		return this.profile() ?? null;
	}

	revoke(sessionId: string): void {
		this.sql.exec(
			"UPDATE auth_sessions SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL",
			Date.now(),
			sessionId,
		);
	}

	/** Signed-in devices, newest sign-in last. Current is flagged for the UI. */
	listDevices(currentSessionId: string): DeviceRow[] {
		const rows = this.sql
			.exec<{
				id: string;
				name: string;
				platform: string;
				user_agent: string;
				created_at: number;
				last_used_at: number;
				expires_at: number;
				device_id: string;
			}>(
				`SELECT s.id, s.user_agent, s.created_at, s.expires_at,
					COALESCE(d.name, '') AS name, COALESCE(d.platform, '') AS platform,
					COALESCE(d.last_used_at, s.last_used_at) AS last_used_at,
					COALESCE(d.id, '') AS device_id
				 FROM auth_sessions s LEFT JOIN devices d ON d.id = s.device_id
				 WHERE s.revoked_at IS NULL AND s.expires_at > ? ORDER BY s.created_at`,
				Date.now(),
			)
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
		const byDevice = this.sql.exec(
			"UPDATE auth_sessions SET revoked_at = ? WHERE device_id = ? AND revoked_at IS NULL",
			now,
			deviceId,
		);
		const revoked =
			byDevice.rowsWritten > 0
				? byDevice
				: this.sql.exec(
						"UPDATE auth_sessions SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL",
						now,
						deviceId,
					);
		if (revoked.rowsWritten === 0) return false;
		this.sql.exec("UPDATE devices SET revoked_at = ? WHERE id = ?", now, deviceId);
		return true;
	}

	renameDevice(deviceId: string, name: string): boolean {
		return this.sql.exec("UPDATE devices SET name = ? WHERE id = ?", name, deviceId).rowsWritten > 0;
	}

	setPushToken(sessionId: string, token: string): void {
		// A token belongs to the one install that holds it now.
		this.sql.exec("UPDATE devices SET push_token = '' WHERE push_token = ?", token);
		this.sql.exec(
			"UPDATE devices SET push_token = ? WHERE id = (SELECT device_id FROM auth_sessions WHERE id = ?)",
			token,
			sessionId,
		);
	}

	/** The push token of a device that is still signed in. */
	pushToken(deviceId: string): string | undefined {
		return this.sql
			.exec<{ push_token: string }>(
				`SELECT d.push_token FROM devices d JOIN auth_sessions s ON s.device_id = d.id
			 WHERE d.id = ? AND d.push_token != '' AND s.revoked_at IS NULL AND s.expires_at > ?`,
				deviceId,
				Date.now(),
			)
			.toArray()[0]?.push_token;
	}

	clearPushToken(token: string): void {
		this.sql.exec("UPDATE devices SET push_token = '' WHERE push_token = ?", token);
	}

	/** Signs out every device except the caller's own session. */
	revokeOtherDevices(currentSessionId: string): number {
		return this.sql.exec(
			"UPDATE auth_sessions SET revoked_at = ? WHERE id != ? AND revoked_at IS NULL",
			Date.now(),
			currentSessionId,
		).rowsWritten;
	}

	rename(displayName: string): Profile {
		this.sql.exec("UPDATE accounts SET display_name = ?, updated_at = ?", displayName, Date.now());
		return this.profile()!;
	}
}
