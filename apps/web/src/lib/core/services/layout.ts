import type { Transport } from "$lib/core/transport.ts";

/** What the server keeps of one chat's workspace layout. */
export type SessionLayout = {
	sessionId: string;
	version: number;
	layoutJson: string;
	updatedAt: number;
};

/** The per-chat layout the desktop saves and restores, at /api/sessions/:id/layout. */
export class LayoutService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	async get(sessionId: string, options: { signal?: AbortSignal } = {}): Promise<SessionLayout | undefined> {
		const reply = (await this.#http.data(`/api/sessions/${sessionId}/layout`, options)) as { layout?: SessionLayout | null };
		return reply.layout ?? undefined;
	}

	/** Saves a layout JSON string; the version comes from the last get or save. */
	async save(sessionId: string, version: number, layoutJson: string, options: { signal?: AbortSignal } = {}): Promise<SessionLayout> {
		const reply = (await this.#http.data(`/api/sessions/${sessionId}/layout`, {
			...options,
			method: "PUT",
			body: { version, layoutJson },
		})) as { layout?: SessionLayout | null };
		return reply.layout ?? { sessionId, version, layoutJson, updatedAt: Date.now() };
	}
}
