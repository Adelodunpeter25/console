import { exactInteger } from "$lib/shared/exact-integer.ts";
import { IdleTimer } from "./abort.ts";
import { HttpError, isAbort, NetworkError } from "./errors.ts";

/** How long a request may go without a byte arriving. It counts silence, not total time. */
const READ_TIMEOUT_MS = 60_000;

/** Where a transport gets its bearer token. */
export type TokenSource = {
	get(): Promise<string>;
	/** Called when the server refused `token`, so the next `get` returns another. */
	drop(token: string): void;
};

export type RequestOptions = {
	method?: string;
	/** Sent as JSON, or as it is when it is form data. */
	body?: unknown;
	headers?: Record<string, string>;
	signal?: AbortSignal;
	/** For a server that works, or an upload that runs, for minutes before the first byte. */
	slow?: boolean;
	timeoutMs?: number;
};

export type Envelope = {
	success: boolean;
	data?: unknown;
	error?: string;
	/** Event-bus position just before the server read a list; too large for a `number`. */
	seq?: bigint;
	hasMore?: boolean;
};

/** HTTP access to one server. It is never pointed at another one. */
export class Transport {
	readonly #base: string;

	constructor(
		readonly url: string,
		private readonly tokens: TokenSource,
	) {
		this.#base = url.replace(/\/+$/, "");
	}

	/** Reads an `{ success, data }` reply and throws the server's error when it failed. */
	async envelope(path: string, options: RequestOptions = {}): Promise<Envelope> {
		return (await this.#envelope(path, options)).body;
	}

	/** An envelope together with the reply's headers, for the ETag of a file. */
	async envelopeWithHeaders(
		path: string,
		options: RequestOptions = {},
	): Promise<{ body: Envelope; headers: Headers }> {
		return this.#envelope(path, options);
	}

	async #envelope(
		path: string,
		options: RequestOptions = {},
	): Promise<{ body: Envelope; headers: Headers }> {
		const { status, bytes, headers } = await this.#read(path, options, "application/json");
		const body = parseEnvelope(bytes);
		if (!body?.success) {
			if (!body && status < 400) throw new Error("The server sent an unexpected reply.");
			throw new HttpError(status, body?.error);
		}
		return { body, headers };
	}

	async data(path: string, options?: RequestOptions): Promise<unknown> {
		return (await this.envelope(path, options)).data;
	}

	/** Reads a reply that is not an envelope. */
	async json(path: string, options: RequestOptions = {}): Promise<unknown> {
		const bytes = await this.#ok(path, options, "application/json");
		return JSON.parse(new TextDecoder().decode(bytes));
	}

	/** Reads a binary protobuf reply. */
	protobuf = (path: string, options: RequestOptions = {}) =>
		this.#ok(path, options, "application/x-protobuf");

	bytes = (path: string, options: RequestOptions = {}) => this.#ok(path, options, "*/*");

	/** An address a player or an <img> can load, which cannot send the header. Only media routes take it. */
	async signedUrl(path: string): Promise<string> {
		const token = await this.tokens.get();
		return `${this.#base}${path}${path.includes("?") ? "&" : "?"}token=${encodeURIComponent(token)}`;
	}

	/**
	 * Opens an event stream. The caller must call `timer.end()` when it is done,
	 * which closes the connection.
	 */
	async stream(path: string, options: RequestOptions = {}) {
		const { response, timer } = await this.#send(path, {
			...options,
			headers: { Accept: "text/event-stream", ...options.headers },
		});
		if (response.ok) return { response, timer };
		try {
			throw await failure(response, timer);
		} finally {
			timer.end();
		}
	}

	async #ok(path: string, options: RequestOptions, accept: string) {
		const { status, bytes } = await this.#read(path, options, accept);
		if (status >= 400) throw new HttpError(status, parseEnvelope(bytes)?.error);
		return bytes;
	}

	async #read(path: string, options: RequestOptions, accept: string) {
		const { response, timer } = await this.#send(path, {
			...options,
			headers: { Accept: accept, ...options.headers },
		});
		try {
			return { status: response.status, bytes: await readAll(response, timer), headers: response.headers };
		} finally {
			timer.end();
		}
	}

	/** Sends once more with a new token when the server refuses the first one. */
	async #send(path: string, options: RequestOptions) {
		const token = await this.tokens.get();
		const sent = await this.#fetch(path, options, token);
		if (sent.response.status !== 401) return sent;
		sent.timer.end();
		this.tokens.drop(token);
		return this.#fetch(path, options, await this.tokens.get());
	}

	async #fetch(path: string, options: RequestOptions, token: string) {
		const { method = "GET", body, headers, signal, slow, timeoutMs = READ_TIMEOUT_MS } = options;
		const form = body instanceof FormData;
		const timer = new IdleTimer(slow ? Number.POSITIVE_INFINITY : timeoutMs, signal);
		try {
			const response = await fetch(this.#base + path, {
				method,
				headers: {
					Authorization: `Bearer ${token}`,
					// A form sets its own type, with the boundary the server needs.
					...(body === undefined || form ? {} : { "Content-Type": "application/json" }),
					...headers,
				},
				body: body === undefined ? undefined : form ? body : JSON.stringify(body),
				signal: timer.signal,
				cache: "no-store",
			});
			timer.touch(timeoutMs);
			return { response, timer };
		} catch (error) {
			timer.end();
			throw networkFailure(error, timer, signal);
		}
	}
}

/** Keeps the caller's own abort as it is and turns everything else into a network error. */
export function networkFailure(error: unknown, timer: IdleTimer, signal?: AbortSignal) {
	if (timer.idle) return new NetworkError("The server stopped answering.", { cause: error });
	if (signal?.aborted || isAbort(error)) return signal?.reason ?? error;
	return new NetworkError(undefined, { cause: error });
}

async function readAll(response: Response, timer: IdleTimer): Promise<Uint8Array> {
	const reader = response.body?.getReader();
	if (!reader) return new Uint8Array();
	const chunks: Uint8Array[] = [];
	let size = 0;
	try {
		for (;;) {
			const { done, value } = await reader.read();
			if (done) break;
			timer.touch();
			chunks.push(value);
			size += value.length;
		}
	} catch (error) {
		throw networkFailure(error, timer, timer.signal);
	}
	if (chunks.length === 1) return chunks[0];
	const bytes = new Uint8Array(size);
	let at = 0;
	for (const chunk of chunks) {
		bytes.set(chunk, at);
		at += chunk.length;
	}
	return bytes;
}

async function failure(response: Response, timer: IdleTimer) {
	return new HttpError(response.status, parseEnvelope(await readAll(response, timer))?.error);
}

function parseEnvelope(bytes: Uint8Array): Envelope | undefined {
	try {
		const text = new TextDecoder().decode(bytes);
		const body = JSON.parse(text);
		if (typeof body?.success !== "boolean") return undefined;
		// Here it is already rounded, so it is read from the text instead.
		return "seq" in body ? { ...body, seq: exactInteger(text, "seq") } : body;
	} catch {
		return undefined;
	}
}
