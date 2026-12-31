import {
	Account,
	AccountApi,
	type AccountSession,
	DEFAULT_CONTROL_PLANE_URL,
	deviceIdOf,
	type KeyValueStorage,
	userMessage,
} from "$lib/core/account.ts";
import type { ServerClient } from "$lib/core/client.ts";
import { Connections, type ServerEntry } from "$lib/core/connections.ts";
import { isSignedOutError } from "$lib/core/errors.ts";
import { ServerTokens } from "$lib/core/server-token.ts";
import { type Readable, Store } from "$lib/core/store.ts";
import { browserName } from "$lib/shared/browser-name.ts";
import { coalesce } from "./coalesce.ts";
import { Layout } from "./layout.ts";
import { ServerHandle } from "./server.ts";

/** A server can get a new address at any time, for one when its tunnel restarts. */
const SERVERS_INTERVAL_MS = 60_000;

export type ConsoleWebOptions = {
	/** `localStorage` in a browser. */
	storage: KeyValueStorage;
	controlPlaneUrl?: string;
	/** How this device reads in the account's device list. */
	deviceName?: string;
};

/** The whole client. A UI makes one and reads everything from here. */
export class ConsoleWeb {
	readonly storage: KeyValueStorage;
	readonly account: Account;
	/** What the window shows, shared by the sidebar, the title bar and the shortcuts. */
	readonly layout: Layout;
	readonly #api: AccountApi;
	readonly #tokens: ServerTokens;
	readonly #connections: Connections;
	readonly #handles = new Map<string, { client: ServerClient; handle: ServerHandle }>();
	readonly #serversError = new Store<string | undefined>(undefined);
	readonly #stopFollowing: () => void;
	#session?: AccountSession;
	#timer?: ReturnType<typeof setInterval>;

	constructor({ storage, controlPlaneUrl, deviceName }: ConsoleWebOptions) {
		this.storage = storage;
		this.#api = new AccountApi(controlPlaneUrl ?? DEFAULT_CONTROL_PLANE_URL);
		this.#tokens = new ServerTokens((serverId) =>
			this.#signedIn((session) => this.#api.serverToken(session.token, serverId)),
		);
		this.#connections = new Connections((serverId) => ({
			get: () => this.#tokens.get(serverId),
			drop: (token) => this.#tokens.drop(serverId, token),
		}));
		this.layout = new Layout(storage);
		this.account = new Account({
			storage,
			api: this.#api,
			deviceName: deviceName ?? browserName(globalThis.navigator?.userAgent ?? ""),
		});
		this.#stopFollowing = this.account.session.subscribe((session) => this.#follow(session));
	}

	/** The account's servers, with how each can be reached now. */
	get servers(): Readable<readonly ServerEntry[]> {
		return this.#connections.entries;
	}

	/** Why the list of servers could not be loaded; the last known list stays. */
	get serversError(): Readable<string | undefined> {
		return this.#serversError;
	}

	/**
	 * Starts using a server and returns its handle, the same one until its address
	 * changes; so ask again when `servers` shows a new `url`. Nothing when the
	 * server is unknown or has no public address.
	 */
	server(id: string): ServerHandle | undefined {
		const client = this.#connections.client(id);
		const held = this.#handles.get(id);
		if (held && held.client === client) return held.handle;
		held?.handle.close();
		this.#handles.delete(id);
		if (!client || !this.#session) return undefined;
		const handle = new ServerHandle({
			id,
			client,
			connections: this.#connections,
			tokenEndsAt: () => this.#tokens.expiresAt(id),
			deviceId: deviceIdOf(this.#session),
		});
		this.#handles.set(id, { client, handle });
		return handle;
	}

	/** Stops using a server and closes its stream. */
	release(id: string) {
		this.#handles.get(id)?.handle.close();
		this.#handles.delete(id);
	}

	/** Call when the browser comes online or the page is shown again. */
	wake() {
		for (const { handle } of this.#handles.values()) handle.wake();
		this.refreshServers();
	}

	/** Asks the account which servers it has. */
	readonly refreshServers = coalesce(async () => {
		const session = this.#session;
		if (!session) return;
		try {
			const servers = await this.#signedIn(({ token }) => this.#api.servers(token));
			if (this.#session !== session) return;
			this.#connections.setServers(servers);
			this.#serversError.set(undefined);
			for (const [id, { client }] of this.#handles) {
				// Gone, or at a new address: the old streams lead nowhere.
				if (this.#connections.client(id) !== client) this.release(id);
			}
			for (const { id } of servers) {
				// A server in use reports on itself through its stream.
				if (!this.#handles.has(id)) this.#connections.probe(id);
			}
		} catch (error) {
			if (this.#session === session) this.#serversError.set(userMessage(error));
		}
	});

	/** Stops everything, for a page that goes away. */
	dispose() {
		this.#stopFollowing();
		this.#follow(undefined);
	}

	#follow(session: AccountSession | undefined) {
		if (session?.token === this.#session?.token) return;
		for (const id of [...this.#handles.keys()]) this.release(id);
		clearInterval(this.#timer);
		this.#session = session;
		this.#tokens.clear();
		this.#connections.setServers([]);
		this.#serversError.set(undefined);
		if (!session) return;
		this.refreshServers();
		this.#timer = setInterval(this.refreshServers, SERVERS_INTERVAL_MS);
	}

	/** Runs a control plane call, and ends the sign-in here when it is no longer accepted. */
	async #signedIn<T>(call: (session: AccountSession) => Promise<T>): Promise<T> {
		const session = this.#session;
		if (!session) throw new Error("Not signed in.");
		try {
			return await call(session);
		} catch (error) {
			if (isSignedOutError(error)) this.account.reject(session);
			throw error;
		}
	}
}

export const createConsoleWeb = (options: ConsoleWebOptions) => new ConsoleWeb(options);
