import { DurableObject } from "cloudflare:workers";

export type PublicKey = JsonWebKey & { kid: string };

const SWEEP_MS = 3600_000; // no rate window is longer than this

/** Singleton: global indexes (email, enrollment code, server id), rate limits and the token signing key. */
export class Directory extends DurableObject {
	private sweptAt = 0;

	constructor(ctx: DurableObjectState, env: Cloudflare.Env) {
		super(ctx, env);
		ctx.storage.sql.exec(`
			CREATE TABLE IF NOT EXISTS emails (email TEXT PRIMARY KEY, account_id TEXT NOT NULL);
			CREATE TABLE IF NOT EXISTS codes (code_hash TEXT PRIMARY KEY, account_id TEXT NOT NULL, expires_at INTEGER NOT NULL);
			CREATE TABLE IF NOT EXISTS servers (server_id TEXT PRIMARY KEY, account_id TEXT NOT NULL);
			CREATE TABLE IF NOT EXISTS shares (token_hash TEXT PRIMARY KEY, account_id TEXT NOT NULL);
			CREATE TABLE IF NOT EXISTS decoys (request_hash TEXT PRIMARY KEY, expires_at INTEGER NOT NULL);
			CREATE TABLE IF NOT EXISTS rate (key TEXT PRIMARY KEY, window_start INTEGER NOT NULL, count INTEGER NOT NULL);`);
	}

	private get sql() {
		return this.ctx.storage.sql;
	}

	claimEmail(email: string, accountId: string): boolean {
		return (
			this.sql.exec("INSERT OR IGNORE INTO emails (email, account_id) VALUES (?, ?)", email, accountId)
				.rowsWritten > 0
		);
	}

	releaseEmail(email: string, accountId: string): void {
		this.sql.exec("DELETE FROM emails WHERE email = ? AND account_id = ?", email, accountId);
	}

	/** Drops every index entry of a deleted account. */
	forget(accountId: string): void {
		this.sql.exec("DELETE FROM emails WHERE account_id = ?", accountId);
		this.sql.exec("DELETE FROM servers WHERE account_id = ?", accountId);
		this.sql.exec("DELETE FROM codes WHERE account_id = ?", accountId);
		this.sql.exec("DELETE FROM shares WHERE account_id = ?", accountId);
	}

	lookupEmail(email: string): string | null {
		return (
			this.sql
				.exec<{ account_id: string }>("SELECT account_id FROM emails WHERE email = ?", email)
				.toArray()[0]?.account_id ?? null
		);
	}

	claimShare(tokenHash: string, accountId: string): void {
		this.sql.exec(
			"INSERT OR REPLACE INTO shares (token_hash, account_id) VALUES (?, ?)",
			tokenHash,
			accountId,
		);
	}

	releaseShare(tokenHash: string, accountId: string): void {
		this.sql.exec(
			"DELETE FROM shares WHERE token_hash = ? AND account_id = ?",
			tokenHash,
			accountId,
		);
	}

	lookupShare(tokenHash: string): string | null {
		return (
			this.sql
				.exec<{ account_id: string }>(
					"SELECT account_id FROM shares WHERE token_hash = ?",
					tokenHash,
				)
				.toArray()[0]?.account_id ?? null
		);
	}

	/** Rate limit and email lookup in one call. The per-email limit slows guessing spread over many IPs. */
	lookupLogin(
		ip: string,
		email: string,
	): { limited: true } | { limited: false; accountId: string | null } {
		if (!this.hit(`login:${ip}`, 20, 10 * 60_000) || !this.hit(`login-email:${email}`, 50, SWEEP_MS))
			return { limited: true };
		return { limited: false, accountId: this.lookupEmail(email) };
	}

	/** Counts one attempt for `key`; false once `limit` is reached inside the window. */
	hit(key: string, limit: number, windowMs: number): boolean {
		const now = Date.now();
		if (now - this.sweptAt >= SWEEP_MS) {
			this.sweptAt = now;
			this.sql.exec("DELETE FROM rate WHERE window_start <= ?", now - SWEEP_MS);
		}
		const row = this.sql
			.exec<{ window_start: number; count: number }>(
				"SELECT window_start, count FROM rate WHERE key = ?",
				key,
			)
			.toArray()[0];
		if (!row || now - row.window_start >= windowMs) {
			this.sql.exec(
				"INSERT OR REPLACE INTO rate (key, window_start, count) VALUES (?, ?, 1)",
				key,
				now,
			);
			return true;
		}
		if (row.count >= limit) return false;
		this.sql.exec("UPDATE rate SET count = count + 1 WHERE key = ?", key);
		return true;
	}

	addCode(codeHash: string, accountId: string, expiresAt: number): void {
		this.sql.exec("DELETE FROM codes WHERE expires_at < ?", Date.now());
		this.sql.exec(
			"INSERT INTO codes (code_hash, account_id, expires_at) VALUES (?, ?, ?)",
			codeHash,
			accountId,
			expiresAt,
		);
	}

	/** Single use: the code is gone after this call, whether or not it was still valid. */
	takeCode(codeHash: string): string | null {
		const row = this.sql
			.exec<{ account_id: string; expires_at: number }>(
				"SELECT account_id, expires_at FROM codes WHERE code_hash = ?",
				codeHash,
			)
			.toArray()[0];
		if (!row) return null;
		this.sql.exec("DELETE FROM codes WHERE code_hash = ?", codeHash);
		return row.expires_at > Date.now() ? row.account_id : null;
	}

	/** An enrollment request for an unknown email, remembered so polling it looks like a real one. */
	addDecoy(requestHash: string, expiresAt: number): void {
		this.sql.exec("DELETE FROM decoys WHERE expires_at < ?", Date.now() - 10 * 60_000);
		this.sql.exec(
			"INSERT INTO decoys (request_hash, expires_at) VALUES (?, ?)",
			requestHash,
			expiresAt,
		);
	}

	decoyStatus(requestHash: string): { status: string } | null {
		const row = this.sql
			.exec<{ expires_at: number }>(
				"SELECT expires_at FROM decoys WHERE request_hash = ?",
				requestHash,
			)
			.toArray()[0];
		return row ? { status: row.expires_at < Date.now() ? "expired" : "pending" } : null;
	}

	indexServer(serverId: string, accountId: string): void {
		this.sql.exec(
			"INSERT OR REPLACE INTO servers (server_id, account_id) VALUES (?, ?)",
			serverId,
			accountId,
		);
	}

	lookupServer(serverId: string): string | null {
		return (
			this.sql
				.exec<{ account_id: string }>("SELECT account_id FROM servers WHERE server_id = ?", serverId)
				.toArray()[0]?.account_id ?? null
		);
	}

	async signingKeys(): Promise<{ pub: PublicKey; priv: JsonWebKey }> {
		let pub = await this.ctx.storage.get<PublicKey>("signing_public");
		let priv = await this.ctx.storage.get<JsonWebKey>("signing_private");
		if (!pub || !priv) {
			const pair = (await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, [
				"sign",
				"verify",
			])) as CryptoKeyPair;
			const jwk = (await crypto.subtle.exportKey("jwk", pair.publicKey)) as JsonWebKey;
			const fresh = {
				pub: { ...jwk, kid: crypto.randomUUID().slice(0, 8), alg: "ES256", use: "sig" },
				priv: (await crypto.subtle.exportKey("jwk", pair.privateKey)) as JsonWebKey,
			};
			// Key generation is not covered by the input gate, so another call may have stored a pair meanwhile.
			pub = await this.ctx.storage.get<PublicKey>("signing_public");
			priv = await this.ctx.storage.get<JsonWebKey>("signing_private");
			if (!pub || !priv) {
				({ pub, priv } = fresh);
				await this.ctx.storage.put({ signing_public: pub, signing_private: priv });
			}
		}
		return { pub, priv };
	}
}
