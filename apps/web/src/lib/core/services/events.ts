import { type LiveStream, liveStream, PING_HEADERS, readSse } from "$lib/core/sse.ts";
import type { Transport } from "$lib/core/transport.ts";
import { type BusFrame, busFrameFrom } from "$lib/core/types/events.ts";

/** The server-wide stream of changes: one connection carries every write. */
export class EventsService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	/** Resolves once the server has answered; the frames after `since` follow. */
	async open(since: bigint | undefined, signal: AbortSignal): Promise<LiveStream<BusFrame>> {
		const { response, timer } = await this.#http.stream(
			`/api/events${since === undefined ? "" : `?since=${since}`}`,
			{ signal, headers: PING_HEADERS },
		);
		return liveStream(readBus(response, timer, signal), timer);
	}
}

async function* readBus(...stream: Parameters<typeof readSse>): AsyncGenerator<BusFrame> {
	for await (const { event, data } of readSse(...stream)) {
		let frame: BusFrame | undefined;
		try {
			frame = busFrameFrom(event, data);
		} catch (error) {
			// Ending the stream over it would only bring the same frame back.
			console.warn("Skipping a server event that could not be read", error);
		}
		if (frame) yield frame;
	}
}
