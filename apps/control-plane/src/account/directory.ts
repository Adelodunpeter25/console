import { DurableObject } from "cloudflare:workers";

/** Singleton: email -> account id, and the token signing key. */
export class Directory extends DurableObject {
	constructor(ctx: DurableObjectState, env: Cloudflare.Env) {
		super(ctx, env);
		ctx.storage.sql.exec("CREATE TABLE IF NOT EXISTS emails (email TEXT PRIMARY KEY, account_id TEXT NOT NULL)");
	}

	claimEmail(email: string, accountId: string): boolean {
		const r = this.ctx.storage.sql.exec("INSERT OR IGNORE INTO emails (email, account_id) VALUES (?, ?)", email, accountId);
		return r.rowsWritten > 0;
	}

	releaseEmail(email: string, accountId: string): void {
		this.ctx.storage.sql.exec("DELETE FROM emails WHERE email = ? AND account_id = ?", email, accountId);
	}

	lookupEmail(email: string): string | null {
		const row = this.ctx.storage.sql.exec<{ account_id: string }>("SELECT account_id FROM emails WHERE email = ?", email).toArray()[0];
		return row?.account_id ?? null;
	}

	/** Public JWK of the ES256 signing key; the key pair is created on first use. */
	async publicKeys(): Promise<{ keys: (JsonWebKey & { kid: string })[] }> {
		let pub = await this.ctx.storage.get<JsonWebKey & { kid: string }>("signing_public");
		if (!pub) {
			const pair = (await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"])) as CryptoKeyPair;
			const kid = crypto.randomUUID().slice(0, 8);
			const jwk = (await crypto.subtle.exportKey("jwk", pair.publicKey)) as JsonWebKey;
			pub = { ...jwk, kid, alg: "ES256", use: "sig" };
			await this.ctx.storage.put("signing_private", await crypto.subtle.exportKey("jwk", pair.privateKey));
			await this.ctx.storage.put("signing_public", pub);
		}
		return { keys: [pub!] };
	}
}
