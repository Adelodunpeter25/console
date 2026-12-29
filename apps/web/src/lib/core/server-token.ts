import type { ServerToken } from "./account.ts";
import { isSignedOutError } from "./errors.ts";

/** Replace a server's token this long before it ends. */
const TOKEN_MARGIN_MS = 60_000;

/** The short-lived tokens servers accept, minted when missing or about to end. */
export class ServerTokens {
	readonly #mint: (serverId: string) => Promise<ServerToken>;
	readonly #held = new Map<string, ServerToken>();
	readonly #minting = new Map<string, Promise<string>>();

	constructor(mint: (serverId: string) => Promise<ServerToken>) {
		this.#mint = mint;
	}

	/** Requests that ask while a token is being minted all share that one mint. */
	get(serverId: string): Promise<string> {
		const held = this.#held.get(serverId);
		if (held && held.expiresAt - Date.now() > TOKEN_MARGIN_MS) return Promise.resolve(held.token);
		const running = this.#minting.get(serverId);
		if (running) return running;
		const minting = this.#renew(serverId, held).finally(() => {
			if (this.#minting.get(serverId) === minting) this.#minting.delete(serverId);
		});
		this.#minting.set(serverId, minting);
		return minting;
	}

	/** Forgets a token its server refused, unless a newer one has replaced it. */
	drop(serverId: string, token: string) {
		if (this.#held.get(serverId)?.token === token) this.#held.delete(serverId);
	}

	/** Whether the token is in its last minute, so a stream that ends now ended for that reason. */
	isSpent(serverId: string) {
		const held = this.#held.get(serverId);
		return !held || held.expiresAt - Date.now() <= TOKEN_MARGIN_MS;
	}

	clear() {
		this.#held.clear();
		this.#minting.clear();
	}

	async #renew(serverId: string, held: ServerToken | undefined): Promise<string> {
		try {
			const minted = await this.#mint(serverId);
			this.#held.set(serverId, minted);
			return minted.token;
		} catch (error) {
			// The control plane may be down while the server still accepts the old token.
			if (held && held.expiresAt > Date.now() && !isSignedOutError(error)) return held.token;
			throw error;
		}
	}
}
