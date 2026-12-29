import { Pause } from "$lib/core/abort.ts";
import { errorText, httpStatus } from "$lib/core/errors.ts";
import type { RunService, RunStream } from "$lib/core/services/run.ts";
import type { RunEvent, RunPrompt } from "$lib/core/types/events.ts";

/** Retries for the prompt itself. A server that cannot spot a repeat gets fewer. */
const SEND_RETRIES = 6;
const SEND_RETRIES_WITHOUT_RESEND = 3;
const SEND_BACKOFF_MS = [1000, 2000, 4000, 8000, 15_000, 30_000];

/** Following a run again after a drop: most drops are over at once, so start almost at once. */
const ATTACH_BACKOFF_MS = [250, 500, 1000, 2000, 4000, 8000, 10_000];

/** Tries after the server refused to let us follow the run, unlike a dropped connection. */
const REFUSED_ATTACHES = 4;

/** Sent when the run ended between the server's check and our subscription. */
const ALREADY_SETTLED = "Run already settled";

export type RunHandlers = {
	/** The server has the prompt; the run goes on with or without this client. */
	accepted(): void;
	event(event: RunEvent): void;
	/** The stream dropped, or came back, while the run goes on. */
	reconnecting(value: boolean): void;
	/** Frames are gone for good, so load the transcript again. New frames wait until this is done. */
	reload(signal: AbortSignal): Promise<void>;
};

export type RunOutcome =
	/** The run ended, whether or not its last frames were seen. */
	| { type: "ended" }
	/** The server never took the prompt, so nothing runs. */
	| { type: "notSent"; error: unknown }
	/** The server keeps refusing to let us follow. */
	| { type: "lost"; error: unknown }
	/** `cancel` was called. */
	| { type: "cancelled" };

/** Sends one prompt, or joins a run in flight, and follows it to its end. */
export class RunController {
	readonly outcome: Promise<RunOutcome>;
	readonly #runs: RunService;
	readonly #sessionId: string;
	readonly #handlers: RunHandlers;
	readonly #cancel = new AbortController();
	readonly #pause = new Pause();

	constructor(
		runs: RunService,
		sessionId: string,
		handlers: RunHandlers,
		/** Leave out to follow the run that is already going. */
		prompt?: RunPrompt,
	) {
		this.#runs = runs;
		this.#sessionId = sessionId;
		this.#handlers = handlers;
		this.outcome = this.#run(prompt).catch((error): RunOutcome => {
			if (this.#cancel.signal.aborted) return { type: "cancelled" };
			return error instanceof NotSent
				? { type: "notSent", error: error.cause }
				: { type: "lost", error };
		});
	}

	/** Stops following. It does not stop the run on the server. */
	cancel() {
		this.#cancel.abort();
	}

	/** The server may be reachable again: skip what is left of the wait. */
	wake() {
		this.#pause.wake();
	}

	async #run(prompt: RunPrompt | undefined): Promise<RunOutcome> {
		const { signal } = this.#cancel;
		let stream: RunStream | undefined;
		// Without a cursor the stream starts now, and only the saved transcript has what came before.
		let since: number | undefined;
		if (prompt) {
			stream = await this.#send(prompt);
			since = 0;
			this.#handlers.accepted();
		}
		let reload = false;
		let drops = 0;
		let refusals = 0;
		for (;;) {
			let ended = false;
			try {
				if (!stream) {
					stream = await this.#runs.attach(this.#sessionId, since, signal);
					reload ||= since === undefined;
				}
				// Loaded with the stream already open, so nothing falls in between.
				if (reload) await this.#handlers.reload(signal);
				reload = false;
				this.#handlers.reconnecting(false);

				let reset = false;
				for await (const { seq, event } of stream) {
					signal.throwIfAborted();
					drops = 0;
					refusals = 0;
					if (event.type === "streamReset") {
						reset = true;
						break;
					}
					if (event.type === "error" && event.message.startsWith(ALREADY_SETTLED)) {
						return { type: "ended" };
					}
					if (event.type === "sessionEnd") ended = true;
					// A queued prompt goes on in the same stream.
					if (event.type === "sessionStart" || event.type === "turnStart") ended = false;
					if (seq !== undefined) since = seq;
					this.#handlers.event(event);
				}
				if (reset) {
					since = undefined;
					continue;
				}
			} catch (error) {
				signal.throwIfAborted();
				const status = httpStatus(error);
				// No active run: it ended while we were not listening.
				if (status === 409 || status === 404) return { type: "ended" };
				if (status !== undefined && status < 500) {
					refusals += 1;
					if (refusals >= REFUSED_ATTACHES) throw error;
				}
			} finally {
				stream?.close();
				stream = undefined;
			}
			// The server closes the stream right after the run's end. A close without
			// one is a restart, or a proxy cutting the connection.
			if (ended) return { type: "ended" };
			// Most drops, like the end of a token, are over with the next try.
			if (drops > 0) this.#handlers.reconnecting(true);
			await this.#pause.wait(step(ATTACH_BACKOFF_MS, drops), signal);
			drops += 1;
		}
	}

	/** The open stream, or `undefined` when an earlier try got through and the run is to be joined. */
	async #send(prompt: RunPrompt): Promise<RunStream | undefined> {
		const { signal } = this.#cancel;
		// A try that broke off with no answer may have reached the server.
		let maybeAccepted = false;
		for (let retries = 0; ; retries += 1) {
			try {
				return await this.#runs.start(this.#sessionId, prompt, signal);
			} catch (error) {
				signal.throwIfAborted();
				const status = httpStatus(error);
				// Another run is active. A server that knows repeats would have answered
				// ours with its stream, so there it is someone else's.
				if (status === 409 && maybeAccepted && !(await this.#canResend())) return undefined;
				if (status === undefined || status >= 500) maybeAccepted = true;
				const refused =
					status !== undefined &&
					status >= 400 &&
					status < 500 &&
					![401, 408, 409, 429].includes(status);
				// A plain 500 is the server's own answer; repeating it for a minute only hides the reason.
				const limit = status === 500 ? SEND_RETRIES_WITHOUT_RESEND : SEND_RETRIES;
				if (refused || retries >= limit) throw new NotSent(error);
				await this.#pause.wait(step(SEND_BACKOFF_MS, retries), signal);
				if (retries >= SEND_RETRIES_WITHOUT_RESEND && !(await this.#canResend())) {
					throw new NotSent(error);
				}
			}
		}
	}

	#canResend = () => this.#runs.supportsResend(this.#cancel.signal).catch(() => false);
}

class NotSent extends Error {
	constructor(cause: unknown) {
		super(errorText(cause), { cause });
	}
}

const step = (delays: readonly number[], index: number) =>
	delays[Math.min(index, delays.length - 1)];
