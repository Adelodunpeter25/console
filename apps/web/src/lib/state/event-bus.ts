import { Pause } from "$lib/core/abort.ts";
import type { EventsService } from "$lib/core/services/events.ts";
import type { BusEvent } from "$lib/core/types/events.ts";
import { advanceCursor } from "$lib/shared/cursors.ts";
import { acceptVersion } from "$lib/shared/realtime.ts";

const RETRY_MS = 250;
const RETRY_MAX_MS = 10_000;
/** A stream that lasted this long was healthy, so the next drop starts from the shortest delay. */
const STABLE_MS = 10_000;
/** How far the server's clock may be ahead of this one. */
const CLOCK_SKEW_MS = 30_000;

export type EventBusHandlers = {
	/** Loads every list this client shows and returns the bus position they were read at. */
	load(signal: AbortSignal): Promise<bigint | undefined>;
	/** Missed events are not coming; everything on screen has to be read again. */
	reset(): void;
	event(event: BusEvent): void;
	connected(): void;
	/** An attempt failed, or an open stream broke. */
	failed(error: unknown): void;
	/** An open stream closed for no known reason. */
	lost(): void;
	/** When the token of a stream opened now ends; the server closes the stream then. */
	tokenEndsAt(): number | undefined;
};

/** Follows one server's stream of changes for as long as it runs. */
export class EventBus {
	readonly #events: EventsService;
	readonly #handlers: EventBusHandlers;
	readonly #pause = new Pause();
	/** Last version applied per entity. */
	readonly #versions = new Map<string, number>();
	#cursor?: bigint;
	#stop?: AbortController;

	constructor(events: EventsService, handlers: EventBusHandlers) {
		this.#events = events;
		this.#handlers = handlers;
	}

	start() {
		if (this.#stop) return;
		const stop = new AbortController();
		this.#stop = stop;
		this.#follow(stop.signal).catch((error) => {
			if (!stop.signal.aborted) throw error;
		});
	}

	/** Closes the stream. A later `start` resumes after the last event seen. */
	stop() {
		this.#stop?.abort();
		this.#stop = undefined;
	}

	/** The server may be reachable again: skip what is left of the wait. */
	wake() {
		this.#pause.wake();
	}

	async #follow(signal: AbortSignal) {
		let delay = RETRY_MS;
		for (;;) {
			let openedAt: number | undefined;
			let tokenEndsAt: number | undefined;
			try {
				if (this.#cursor === undefined) {
					this.#cursor = await this.#handlers.load(signal);
					this.#handlers.connected();
				}
				const stream = await this.#events.open(this.#cursor, signal);
				openedAt = Date.now();
				tokenEndsAt = this.#handlers.tokenEndsAt();
				this.#handlers.connected();
				for await (const frame of stream) {
					signal.throwIfAborted();
					if (frame.type === "event") {
						this.#cursor = advanceCursor(this.#cursor, frame.seq);
						if (this.#isNew(frame)) this.#handlers.event(frame);
						continue;
					}
					this.#cursor = frame.seq;
					// Versions start over with the server, so the lists read next must win.
					this.#versions.clear();
					this.#handlers.reset();
				}
				signal.throwIfAborted();
				// The server closes the stream when the token it was opened with ends.
				if (tokenEndsAt !== undefined && Date.now() >= tokenEndsAt - CLOCK_SKEW_MS) {
					delay = RETRY_MS;
					continue;
				}
				this.#handlers.lost();
			} catch (error) {
				signal.throwIfAborted();
				this.#handlers.failed(error);
			}
			if (openedAt !== undefined && Date.now() - openedAt >= STABLE_MS) delay = RETRY_MS;
			await this.#pause.wait(delay, signal);
			delay = Math.min(delay * 2, RETRY_MAX_MS);
		}
	}

	#isNew({ entity, id, version }: BusEvent) {
		// These say that something happened, not what an entity looks like now.
		if (entity === "message" || entity === "notification") return true;
		const key = `${entity}:${id}`;
		if (!acceptVersion(this.#versions.get(key), version)) return false;
		this.#versions.set(key, version);
		return true;
	}
}
