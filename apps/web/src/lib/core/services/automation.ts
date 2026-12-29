import type { Transport } from "$lib/core/transport.ts";

type Scheduled = { sessionId: string; status: string };

/** Which chats have a scheduled run or a webhook waiting, for the sidebar marker. */
export class AutomationService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	/** Chats with an automation that is active or paused. */
	async automationChats(signal?: AbortSignal): Promise<string[]> {
		const list = ((await this.#http.data("/api/automations", { signal })) ?? []) as Scheduled[];
		return list.filter(({ status }) => status === "active" || status === "paused").map(({ sessionId }) => sessionId);
	}

	/** Chats with a webhook subscription that is active. */
	async webhookChats(signal?: AbortSignal): Promise<string[]> {
		const list = ((await this.#http.data("/api/webhooks", { signal })) ?? []) as Scheduled[];
		return list.filter(({ status }) => status === "active").map(({ sessionId }) => sessionId);
	}
}
