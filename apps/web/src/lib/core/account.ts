import { AccountError, NetworkError } from "./errors.ts";
import { type Readable, Store } from "./store.ts";

export const DEFAULT_CONTROL_PLANE_URL = "https://control-plane.adelodunpeter.workers.dev";

const REQUEST_TIMEOUT_MS = 20_000;
const SESSION_KEY = "console.account";
/** Kept through a sign-out, so this browser stays one device on the account. */
const DEVICE_KEY = "console.device";

/** The part of `localStorage` the client uses. */
export type KeyValueStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">;

export type AccountProfile = { id: string; email: string; displayName: string };

/** The saved sign-in. */
export type AccountSession = { token: string; expiresAt: number; profile: AccountProfile };

export type AccountServer = {
	id: string;
	name: string;
	platform: string;
	version: string;
	/** The https address; empty when the server has no public one. */
	relayUrl: string;
	lastHeartbeatAt?: number;
};

export type ServerToken = { token: string; expiresAt: number };

/** The id servers know this sign-in by. It is also the `origin` of the bus events it causes. */
export const deviceIdOf = (session: AccountSession) => `acct:${session.token.split(".")[1] ?? ""}`;

/** Text safe to show: the control plane's own wording, or a plain network sentence. */
export const userMessage = (error: unknown) =>
	error instanceof AccountError
		? error.message
		: "Could not reach Console. Check your connection and try again.";

/** Plain calls to the control plane, which is not the user's own server. */
export class AccountApi {
	readonly #base: string;

	constructor(url: string) {
		this.#base = url.replace(/\/+$/, "");
	}

	async signUp(name: string, email: string, password: string) {
		await this.#call("POST", "/v1/auth/signup", undefined, {
			email,
			password,
			display_name: name,
		});
	}

	async signIn(email: string, password: string, device: { name: string; id: string | null }) {
		const reply = await this.#call("POST", "/v1/auth/login", undefined, {
			email,
			password,
			platform: "web",
			device_name: device.name || undefined,
			device_id: device.id || undefined,
		});
		const session: AccountSession = {
			token: reply.token,
			expiresAt: reply.expires_at,
			profile: profileFrom(reply.account),
		};
		return { session, deviceId: (reply.device_id as string) || "" };
	}

	async signOut(token: string) {
		await this.#call("POST", "/v1/auth/logout", token, {});
	}

	async profile(token: string): Promise<AccountProfile> {
		return profileFrom((await this.#call("GET", "/v1/me", token)).account);
	}

	async rename(token: string, displayName: string): Promise<AccountProfile> {
		const reply = await this.#call("PATCH", "/v1/me", token, { display_name: displayName });
		return profileFrom(reply.account);
	}

	async servers(token: string): Promise<AccountServer[]> {
		const reply = await this.#call("GET", "/v1/app/servers", token);
		return (reply.servers ?? []).map((server: Record<string, unknown>) => ({
			id: server.id,
			name: server.name ?? "",
			platform: server.platform ?? "",
			version: server.version ?? "",
			relayUrl: server.relay_url ?? "",
			lastHeartbeatAt: server.last_heartbeat_at ?? undefined,
		}));
	}

	/** A 15 minute token that one server accepts as this account. */
	async serverToken(token: string, serverId: string): Promise<ServerToken> {
		const reply = await this.#call("POST", "/v1/app/token", token, { server_id: serverId });
		return { token: reply.token, expiresAt: reply.expires_at };
	}

	async #call(method: string, path: string, token?: string, body?: unknown): Promise<any> {
		let response: Response;
		let text: string;
		try {
			response = await fetch(this.#base + path, {
				method,
				headers: {
					...(token && { Authorization: `Bearer ${token}` }),
					...(body !== undefined && { "Content-Type": "application/json" }),
				},
				body: body === undefined ? undefined : JSON.stringify(body),
				signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
				cache: "no-store",
			});
			text = await response.text();
		} catch (error) {
			throw new NetworkError("Could not reach Console.", { cause: error });
		}
		if (response.ok) return JSON.parse(text);
		const error = errorBody(text);
		throw new AccountError(response.status, error?.code ?? "", error?.message ?? "");
	}
}

function errorBody(text: string): { code?: string; message?: string } | undefined {
	try {
		return JSON.parse(text)?.error;
	} catch {
		return undefined;
	}
}

const profileFrom = (account?: Record<string, string>): AccountProfile => ({
	id: account?.id ?? "",
	email: account?.email ?? "",
	displayName: account?.display_name ?? "",
});

export type AccountState =
	| { status: "signedOut"; error?: string }
	| { status: "busy" }
	| { status: "signedIn"; profile: AccountProfile };

export type AccountOptions = {
	storage: KeyValueStorage;
	api: AccountApi;
	/** How this device reads in the account's device list. */
	deviceName: string;
};

/** The sign-in, saved in storage that other tabs of the same browser share. */
export class Account implements Readable<AccountState> {
	readonly #options: AccountOptions;
	readonly #state: Store<AccountState>;
	readonly #session: Store<AccountSession | undefined>;

	constructor(options: AccountOptions) {
		this.#options = options;
		const session = this.#load();
		this.#session = new Store(session);
		this.#state = new Store<AccountState>(stateOf(session));
	}

	/** The current sign-in, for the parts of the client that need its token. */
	get session(): Readable<AccountSession | undefined> {
		return this.#session;
	}

	get = () => this.#state.get();

	subscribe = (run: (state: AccountState) => void) => this.#state.subscribe(run);

	/** Resolves to whether the sign-in worked; the state holds the error when it did not. */
	signIn = (email: string, password: string) =>
		this.#submit(credentialsProblem(email, password), () => this.#signIn(email, password));

	/** Creates the account, then signs in to it. */
	signUp = (name: string, email: string, password: string) => {
		const problem =
			credentialsProblem(email, password) ??
			(!name.trim()
				? "Enter your name."
				: password.length < 8
					? "Password must be at least 8 characters."
					: undefined);
		return this.#submit(problem, async () => {
			await this.#options.api.signUp(name.trim(), email.trim(), password);
			await this.#signIn(email, password);
		});
	};

	/** Signs out here at once; the server hears of it when it can be reached. */
	signOut = async () => {
		const session = this.#session.get();
		if (!session) return;
		this.#options.storage.removeItem(SESSION_KEY);
		this.#apply(undefined);
		await this.#options.api.signOut(session.token).catch(() => {});
	};

	/**
	 * The control plane refused `session`. Another tab may have signed in again
	 * since, and that newer sign-in is taken over instead of being thrown away.
	 */
	reject(session: AccountSession) {
		if (this.#session.get()?.token !== session.token) return;
		const stored = this.#load();
		if (stored && stored.token !== session.token) {
			this.#apply(stored);
			return;
		}
		this.#options.storage.removeItem(SESSION_KEY);
		this.#apply(undefined, "Your sign-in has ended. Sign in again.");
	}

	/** Follows a sign-in or sign-out made in another tab; call it on a `storage` event. */
	sync = () => {
		if (this.#state.get().status === "busy") return;
		const stored = this.#load();
		if (stored?.token !== this.#session.get()?.token) this.#apply(stored);
	};

	async #submit(problem: string | undefined, work: () => Promise<void>): Promise<boolean> {
		if (this.#state.get().status === "busy") return false;
		if (problem) {
			this.#state.set({ status: "signedOut", error: problem });
			return false;
		}
		this.#state.set({ status: "busy" });
		try {
			await work();
			return true;
		} catch (error) {
			this.#apply(undefined, userMessage(error));
			return false;
		}
	}

	async #signIn(email: string, password: string) {
		const { api, storage, deviceName } = this.#options;
		const { session, deviceId } = await api.signIn(email.trim(), password, {
			name: deviceName,
			id: storage.getItem(DEVICE_KEY),
		});
		if (deviceId) storage.setItem(DEVICE_KEY, deviceId);
		storage.setItem(SESSION_KEY, JSON.stringify(session));
		this.#apply(session);
	}

	#apply(session: AccountSession | undefined, error?: string) {
		this.#session.set(session);
		this.#state.set(stateOf(session, error));
	}

	#load(): AccountSession | undefined {
		try {
			const saved = JSON.parse(this.#options.storage.getItem(SESSION_KEY) ?? "null");
			return typeof saved?.token === "string" && saved.token ? saved : undefined;
		} catch {
			return undefined;
		}
	}
}

const stateOf = (session: AccountSession | undefined, error?: string): AccountState =>
	session ? { status: "signedIn", profile: session.profile } : { status: "signedOut", error };

function credentialsProblem(email: string, password: string): string | undefined {
	if (!email.trim()) return "Enter your email.";
	return password ? undefined : "Enter your password.";
}
