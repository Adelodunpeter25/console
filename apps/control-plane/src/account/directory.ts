import { DurableObject } from "cloudflare:workers";

type PublicKey = JsonWebKey & { kid: string };

var b64url = (b: ArrayBuffer | Uint8Array | string) => {
	const bytes = typeof b === "string" ? new TextEncoder().encode(b) : new Uint8Array(b);
	return btoa(String.fromCharCode(...bytes)).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
};

/** Singleton: global indexes (email, enrollment code, server id), rate limits and the token signing key. */
export class Directory extends DurableObject {
	private signingKey?: CryptoKey;

	constructor(ctx: DurableObjectState, env: Cloudflare.Env) {
		super(ctx, env);
		ctx.storage.sql.exec(`
			CREATE TABLE IF NOT EXISTS emails (email TEXT PRIMARY KEY, account_id TEXT NOT NULL);
			CREATE TABLE IF NOT EXISTS codes (code_hash TEXT PRIMARY KEY, account_id TEXT NOT NULL, expires_at INTEGER NOT NULL);
			CREATE TABLE IF NOT EXISTS servers (server_id TEXT PRIMARY KEY, account_id TEXT NOT NULL);
			CREATE TABLE IF NOT EXISTS relay_names (name TEXT PRIMARY KEY, server_id TEXT NOT NULL);
			CREATE TABLE IF NOT EXISTS rate (key TEXT PRIMARY KEY, window_start INTEGER NOT NULL, count INTEGER NOT NULL);`);
	}

	claimEmail(email: string, accountId: string): boolean {
		return this.ctx.storage.sql.exec("INSERT OR IGNORE INTO emails (email, account_id) VALUES (?, ?)", email, accountId).rowsWritten > 0;
	}

	releaseEmail(email: string, accountId: string): void {
		this.ctx.storage.sql.exec("DELETE FROM emails WHERE email = ? AND account_id = ?", email, accountId);
	}

	lookupEmail(email: string): string | null {
		return this.ctx.storage.sql.exec<{ account_id: string }>("SELECT account_id FROM emails WHERE email = ?", email).toArray()[0]?.account_id ?? null;
	}

	/** Counts one attempt for `key`; false once `limit` is reached inside the window. */
	hit(key: string, limit: number, windowMs: number): boolean {
		const now = Date.now();
		const row = this.ctx.storage.sql.exec<{ window_start: number; count: number }>("SELECT window_start, count FROM rate WHERE key = ?", key).toArray()[0];
		if (!row || now - row.window_start >= windowMs) {
			this.ctx.storage.sql.exec("INSERT OR REPLACE INTO rate (key, window_start, count) VALUES (?, ?, 1)", key, now);
			return true;
		}
		if (row.count >= limit) return false;
		this.ctx.storage.sql.exec("UPDATE rate SET count = count + 1 WHERE key = ?", key);
		return true;
	}

	addCode(codeHash: string, accountId: string, expiresAt: number): void {
		this.ctx.storage.sql.exec("DELETE FROM codes WHERE expires_at < ?", Date.now());
		this.ctx.storage.sql.exec("INSERT INTO codes (code_hash, account_id, expires_at) VALUES (?, ?, ?)", codeHash, accountId, expiresAt);
	}

	/** Single use: the code is gone after this call, whether or not it was still valid. */
	takeCode(codeHash: string): string | null {
		const row = this.ctx.storage.sql.exec<{ account_id: string; expires_at: number }>("SELECT account_id, expires_at FROM codes WHERE code_hash = ?", codeHash).toArray()[0];
		if (!row) return null;
		this.ctx.storage.sql.exec("DELETE FROM codes WHERE code_hash = ?", codeHash);
		return row.expires_at > Date.now() ? row.account_id : null;
	}

	indexServer(serverId: string, accountId: string): void {
		this.ctx.storage.sql.exec("INSERT OR REPLACE INTO servers (server_id, account_id) VALUES (?, ?)", serverId, accountId);
	}

	lookupServer(serverId: string): string | null {
		return this.ctx.storage.sql.exec<{ account_id: string }>("SELECT account_id FROM servers WHERE server_id = ?", serverId).toArray()[0]?.account_id ?? null;
	}

	/** Claims a relay name for a server. False when another server owns it. */
	claimRelayName(name: string, serverId: string): boolean {
		return this.ctx.storage.sql.exec(
			"INSERT OR IGNORE INTO relay_names (name, server_id) VALUES (?, ?)",
			name, serverId).rowsWritten > 0;
	}

	releaseRelayName(name: string, serverId: string): void {
		this.ctx.storage.sql.exec("DELETE FROM relay_names WHERE name = ? AND server_id = ?", name, serverId);
	}

	relayNameOwner(name: string): string | null {
		return this.ctx.storage.sql.exec<{ server_id: string }>("SELECT server_id FROM relay_names WHERE name = ?", name).toArray()[0]?.server_id ?? null;
	}

	private async keys(): Promise<{ pub: PublicKey; priv: JsonWebKey }> {
		let pub = await this.ctx.storage.get<PublicKey>("signing_public");
		let priv = await this.ctx.storage.get<JsonWebKey>("signing_private");
		if (!pub || !priv) {
			const pair = (await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"])) as CryptoKeyPair;
			const jwk = (await crypto.subtle.exportKey("jwk", pair.publicKey)) as JsonWebKey;
			pub = { ...jwk, kid: crypto.randomUUID().slice(0, 8), alg: "ES256", use: "sig" };
			priv = (await crypto.subtle.exportKey("jwk", pair.privateKey)) as JsonWebKey;
			await this.ctx.storage.put("signing_private", priv);
			await this.ctx.storage.put("signing_public", pub);
		}
		return { pub, priv };
	}

	async publicKeys(): Promise<{ keys: PublicKey[] }> {
		return { keys: [(await this.keys()).pub] };
	}

	/** Signs claims as a compact ES256 token: header.payload.signature. */
	async sign(claims: Record<string, unknown>): Promise<string> {
		const { pub, priv } = await this.keys();
		// Import once per DO instance; re-importing on every mint was pure waste.
		const key = (this.signingKey ??= await crypto.subtle.importKey("jwk", priv, { name: "ECDSA", namedCurve: "P-256" }, false, ["sign"]));
		const head = b64url(JSON.stringify({ alg: "ES256", typ: "JWT", kid: pub.kid }));
		const body = b64url(JSON.stringify({ v: 1, iss: "console-control-plane", ...claims }));
		const sig = await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key, new TextEncoder().encode(`${head}.${body}`));
		return `${head}.${body}.${b64url(sig)}`;
	}
}
