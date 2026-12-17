import { DurableObject } from "cloudflare:workers";
import { randomToken, sha256Hex } from "../http.ts";
import { hashPassword, verifyPassword } from "./password.ts";

var SESSION_TTL_MS = 7 * 24 * 3600 * 1000;

export type Profile = {
	id: string;
	email: string;
	display_name: string;
	created_at: number;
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
			);`);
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
	async login(password: string, userAgent: string): Promise<{ token: string; expires_at: number; account: Profile } | null> {
		const row = this.ctx.storage.sql.exec<{ id: string; password_hash: string }>("SELECT id, password_hash FROM accounts LIMIT 1").toArray()[0];
		if (!row || !(await verifyPassword(password, row.password_hash))) return null;
		const secret = randomToken();
		const now = Date.now();
		const expires = now + SESSION_TTL_MS;
		const sid = crypto.randomUUID();
		this.ctx.storage.sql.exec(
			"INSERT INTO auth_sessions (id, secret_hash, user_agent, created_at, expires_at) VALUES (?, ?, ?, ?, ?)",
			sid, await sha256Hex(secret), userAgent.slice(0, 200), now, expires,
		);
		return { token: `${row.id}.${sid}.${secret}`, expires_at: expires, account: this.profile()! };
	}

	async authenticate(sessionId: string, secret: string): Promise<Profile | null> {
		const row = this.ctx.storage.sql
			.exec<{ secret_hash: string; expires_at: number; revoked_at: number | null }>(
				"SELECT secret_hash, expires_at, revoked_at FROM auth_sessions WHERE id = ?", sessionId)
			.toArray()[0];
		if (!row || row.revoked_at || row.expires_at < Date.now()) return null;
		return row.secret_hash === (await sha256Hex(secret)) ? (this.profile() ?? null) : null;
	}

	revoke(sessionId: string): void {
		this.ctx.storage.sql.exec("UPDATE auth_sessions SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL", Date.now(), sessionId);
	}

	rename(displayName: string): Profile {
		this.ctx.storage.sql.exec("UPDATE accounts SET display_name = ?, updated_at = ?", displayName, Date.now());
		return this.profile()!;
	}
}
