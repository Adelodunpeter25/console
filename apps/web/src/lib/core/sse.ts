import type { IdleTimer } from "./abort.ts";
import { networkFailure } from "./transport.ts";

/** The server clamps the wish to 5..15 s and answers with what it will do. */
export const PING_HEADERS = { "X-Ping-Seconds": "5" };

const DEFAULT_PING_SECONDS = 15;

export type SseFrame = { event: string; id: string; data: string };

/** An open stream. Whoever holds it closes it, also when it was never read. */
export type LiveStream<T> = AsyncIterable<T> & { close(): void };

export const liveStream = <T>(frames: AsyncGenerator<T>, timer: IdleTimer): LiveStream<T> => ({
	[Symbol.asyncIterator]: () => frames,
	close: () => timer.end(),
});

/**
 * Reads the frames of an event stream and ends when the server closes it. A
 * lost or silent connection throws a `NetworkError`. Leaving the loop early
 * closes the connection.
 */
export async function* readSse(
	response: Response,
	timer: IdleTimer,
	signal?: AbortSignal,
): AsyncGenerator<SseFrame> {
	// Hidden from a cross-origin page unless the server exposes it.
	const ping = Number(response.headers.get("X-Ping-Seconds")) || DEFAULT_PING_SECONDS;
	const reader = response.body?.getReader();
	const decoder = new TextDecoder();
	// Text after the last line break. Kept in pieces, so one line of several
	// megabytes is not read again from its start with every chunk.
	let held: string[] = [];
	let event = "";
	let id = "";
	let data: string[] = [];

	try {
		// Three missed pings mean the connection is dead, though it still looks open.
		timer.touch(ping * 3 * 1000);
		while (reader) {
			let chunk: ReadableStreamReadResult<Uint8Array>;
			try {
				chunk = await reader.read();
			} catch (error) {
				throw networkFailure(error, timer, signal);
			}
			if (chunk.done) return;
			timer.touch();
			const text = decoder.decode(chunk.value, { stream: true });
			const end = text.lastIndexOf("\n");
			if (end < 0) {
				held.push(text);
				continue;
			}
			const complete = held.join("") + text.slice(0, end);
			held = [text.slice(end + 1)];
			for (const raw of complete.split("\n")) {
				const line = raw.endsWith("\r") ? raw.slice(0, -1) : raw;
				if (!line) {
					if (data.length) yield { event: event || "message", id, data: data.join("\n") };
					event = "";
					data = [];
					continue;
				}
				const colon = line.indexOf(":");
				if (colon === 0) continue;
				const field = colon < 0 ? line : line.slice(0, colon);
				const value = colon < 0 ? "" : line.slice(colon + 1).replace(/^ /, "");
				if (field === "data") data.push(value);
				else if (field === "event") event = value;
				else if (field === "id") id = value;
			}
		}
	} finally {
		timer.end();
	}
}
