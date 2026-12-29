import type { Transport } from "$lib/core/transport.ts";
import { decode } from "$lib/core/types/common.ts";
import { SttStatusSchema, SttTranscriptSchema } from "$lib/gen/console/v1/stt_pb";

/** Dictation: the server holds the speech-to-text credentials and turns audio into text. */
export class SttService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	/** Whether a provider is set up; without one the mic stays off. */
	async configured(signal?: AbortSignal): Promise<boolean> {
		return decode(SttStatusSchema, await this.#http.data("/api/stt/status", { signal })).configured ?? false;
	}

	async transcribe(wav: Blob, signal?: AbortSignal): Promise<string> {
		const form = new FormData();
		form.set("audio", wav, "dictation.wav");
		const data = await this.#http.data("/api/stt/transcribe", { method: "POST", body: form, slow: true, signal });
		return decode(SttTranscriptSchema, data).text;
	}
}
