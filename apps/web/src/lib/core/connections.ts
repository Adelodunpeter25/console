import { confirmedOffline } from "$lib/shared/realtime.ts";
import type { AccountServer } from "./account.ts";
import { ServerClient } from "./client.ts";
import { classifyFailure } from "./errors.ts";
import { type Readable, Store } from "./store.ts";
import type { TokenSource } from "./transport.ts";

const PROBE_TIMEOUT_MS = 8000;

export type ServerStatus =
	/** Not checked yet. */
	| "unknown"
	| "probing"
	| "online"
	/** The connection dropped and is retrying; not yet confirmed offline. */
	| "reconnecting"
	/** No connection could be made for the whole grace window. */
	| "offline"
	/** The server is there but does not accept this account. */
	| "unauthorized"
	/** The server reports no address that a browser can reach. */
	| "noAddress";

export type ServerEntry = {
	id: string;
	name: string;
	platform: string;
	version: string;
	/** The address in use; empty when the server has no public one. */
	url: string;
	status: ServerStatus;
	lastHeartbeatAt?: number;
};

type Connection = {
	client?: ServerClient;
	/** Failed attempts in the current window, and when that window began. */
	failures: number;
	windowStart: number;
};

/** One client per server, kept apart, with what is known about reaching each. */
export class Connections {
	readonly #tokensFor: (serverId: string) => TokenSource;
	readonly #connections = new Map<string, Connection>();
	readonly #entries = new Store<readonly ServerEntry[]>([]);

	constructor(tokensFor: (serverId: string) => TokenSource) {
		this.#tokensFor = tokensFor;
	}

	get entries(): Readable<readonly ServerEntry[]> {
		return this.#entries;
	}

	/** Takes the account's list. An unchanged address keeps its client and status. */
	setServers(servers: readonly AccountServer[]) {
		const known = new Map(this.#entries.get().map((entry) => [entry.id, entry]));
		const next = servers.map(({ relayUrl: url, ...server }): ServerEntry => {
			const before = known.get(server.id);
			if (before?.url === url && this.#connections.has(server.id)) {
				return { ...server, url, status: before.status };
			}
			this.#connections.set(server.id, {
				client: url ? new ServerClient(url, this.#tokensFor(server.id)) : undefined,
				failures: 0,
				windowStart: Date.now(),
			});
			return { ...server, url, status: url ? "unknown" : "noAddress" };
		});
		for (const id of this.#connections.keys()) {
			if (!next.some((entry) => entry.id === id)) this.#connections.delete(id);
		}
		this.#entries.set(next);
	}

	client = (id: string) => this.#connections.get(id)?.client;

	status = (id: string): ServerStatus =>
		this.#entries.get().find((entry) => entry.id === id)?.status ?? "unknown";

	/** A stream opened, a list arrived, or a probe worked. */
	markOnline(id: string) {
		this.#settle(id, "online");
	}

	/** Starts a new window without calling the server down, for streams restarted on purpose. */
	beginReconnect(id: string) {
		this.#settle(id, "reconnecting");
	}

	/** Any HTTP answer proves the server is there; only a failed connection counts against it. */
	noteFailure(id: string, error: unknown) {
		switch (classifyFailure(error)) {
			case "unreachable":
				this.noteLost(id);
				break;
			case "unauthorized":
				this.#settle(id, "unauthorized");
				break;
			case "answered":
				this.#settle(id, "online");
				break;
		}
	}

	/** One failed connection, or an open stream that broke. */
	noteLost(id: string) {
		const connection = this.#connections.get(id);
		const status = this.status(id);
		if (!connection?.client || status === "offline") return;
		if (status !== "reconnecting") {
			connection.failures = 0;
			connection.windowStart = Date.now();
		}
		connection.failures += 1;
		const down = confirmedOffline(connection.failures, Date.now() - connection.windowStart);
		this.#setStatus(id, down ? "offline" : "reconnecting");
	}

	/** Checks that a server answers. A failed check never demotes one known to be online. */
	async probe(id: string): Promise<ServerStatus> {
		const client = this.client(id);
		if (!client) return this.status(id);
		if (this.status(id) === "unknown") this.#setStatus(id, "probing");
		try {
			await client.projects.list({ timeoutMs: PROBE_TIMEOUT_MS });
			if (this.client(id) === client) this.markOnline(id);
		} catch (error) {
			if (this.client(id) !== client || this.status(id) === "online") return this.status(id);
			this.noteFailure(id, error);
			if (this.status(id) === "probing") this.#setStatus(id, "unknown");
		}
		return this.status(id);
	}

	#settle(id: string, status: ServerStatus) {
		const connection = this.#connections.get(id);
		if (!connection?.client) return;
		connection.failures = 0;
		connection.windowStart = Date.now();
		this.#setStatus(id, status);
	}

	#setStatus(id: string, status: ServerStatus) {
		if (this.status(id) === status) return;
		this.#entries.update((entries) =>
			entries.map((entry) => (entry.id === id ? { ...entry, status } : entry)),
		);
	}
}
