import { type LiveStream, liveStream, PING_HEADERS, readSse } from "$lib/core/sse.ts";
import { StepText, TEXT_ONCE_HEADERS } from "$lib/core/step-text.ts";
import type { RequestOptions, Transport } from "$lib/core/transport.ts";
import type { ImageAttachment } from "$lib/core/types/agent.ts";
import { decode } from "$lib/core/types/common.ts";
import { type RunEvent, type RunPrompt, runEventFrom } from "$lib/core/types/events.ts";
import { type BackgroundWork, queuedPromptFrom } from "$lib/core/types/session.ts";
import { QueuedPromptSchema } from "$lib/gen/console/v1/session_pb";

/** One run event with the sequence to resume after it. */
export type RunFrame = { seq?: number; event: RunEvent };

export type UploadedFile = { name: string; path: string; size: number };

export type PastedFile = { name: string; path: string; lines: number; bytes: number };

const path = (id: string, rest: string) => `/api/sessions/${encodeURIComponent(id)}${rest}`;

/** An uploaded attachment travels as its server path, never as its bytes. */
const attachmentBody = ({ data, mimeType, path }: ImageAttachment) =>
	path ? { path, mimeType } : { data, mimeType };

const promptBody = (prompt: RunPrompt) => ({
	...prompt,
	attachments: prompt.attachments?.map(attachmentBody),
});

/** Inline pictures can take minutes to upload. */
const isSlow = (prompt: RunPrompt) => !!prompt.attachments?.length || !!prompt.annotations?.length;

export class RunService {
	readonly #http: Transport;
	#resendSupported?: boolean;

	constructor(http: Transport) {
		this.#http = http;
	}

	/**
	 * Whether the server knows a prompt it already took, which makes sending one
	 * again safe. Only a real answer is remembered.
	 */
	async supportsResend(signal?: AbortSignal): Promise<boolean> {
		if (this.#resendSupported === undefined) {
			const version = (await this.#http.json("/api/version", { signal })) as {
				features?: string[];
			};
			this.#resendSupported = version.features?.includes("clientMessageId") ?? false;
		}
		return this.#resendSupported;
	}

	/** Starts a run. Resolves once the server has accepted the prompt. */
	start = (id: string, prompt: RunPrompt, signal: AbortSignal) =>
		this.#open(
			path(id, "/run"),
			{ method: "POST", body: promptBody(prompt), slow: isSlow(prompt) },
			signal,
		);

	/** Joins a run in flight, replaying what followed `since`. A 409 means there is none. */
	attach = (id: string, since: number | undefined, signal: AbortSignal) =>
		this.#open(path(id, `/run/stream${since === undefined ? "" : `?since=${since}`}`), {}, signal);

	/** Stops the run and the background work it left behind. */
	async abort(id: string) {
		await this.#http.envelope(path(id, "/abort"), { method: "POST" });
	}

	async answer(id: string, requestId: string, answer: string | string[]) {
		await this.#http.envelope(path(id, "/answer"), {
			method: "POST",
			body: { requestId, answer },
		});
	}

	async queue(id: string, prompt: RunPrompt) {
		const data = await this.#http.data(path(id, "/queue"), {
			method: "POST",
			body: promptBody(prompt),
			slow: isSlow(prompt),
		});
		return queuedPromptFrom(decode(QueuedPromptSchema, data));
	}

	async removeQueued(id: string, queueId: string) {
		await this.#http.envelope(path(id, `/queue/${encodeURIComponent(queueId)}`), {
			method: "DELETE",
		});
	}

	/** Stops the current turn and runs this prompt next. */
	async steer(id: string, prompt: RunPrompt) {
		await this.#http.envelope(path(id, "/steer"), {
			method: "POST",
			body: promptBody(prompt),
			slow: isSlow(prompt),
		});
	}

	/** Steers with a queued prompt; the server takes it off the queue itself. */
	async steerQueued(id: string, queueId: string) {
		await this.#http.envelope(path(id, `/steer/${encodeURIComponent(queueId)}`), {
			method: "POST",
		});
	}

	/** Stores a large paste as a file and returns the path to mention. */
	async paste(id: string, text: string): Promise<PastedFile> {
		const options = { method: "POST", body: { text }, slow: true };
		return (await this.#http.data(path(id, "/pastes"), options)) as PastedFile;
	}

	async upload(id: string, file: Blob, name: string, signal?: AbortSignal): Promise<UploadedFile> {
		const body = new FormData();
		body.append("file", file, name);
		const options = { method: "POST", body, slow: true, signal };
		return (await this.#http.data(path(id, "/uploads"), options)) as UploadedFile;
	}

	async deleteUpload(id: string, filePath: string) {
		await this.#http.envelope(path(id, "/uploads"), {
			method: "DELETE",
			body: { path: filePath },
		});
	}

	async backgroundWork(id: string, signal?: AbortSignal): Promise<BackgroundWork[]> {
		return ((await this.#http.data(path(id, "/background-work"), { signal })) ??
			[]) as BackgroundWork[];
	}

	async cancelBackgroundWork(id: string, workId: string) {
		await this.#http.envelope(path(id, `/background-work/${encodeURIComponent(workId)}/cancel`), { method: "POST" });
	}

	async #open(url: string, options: RequestOptions, signal: AbortSignal): Promise<RunStream> {
		const { response, timer } = await this.#http.stream(url, {
			...options,
			signal,
			headers: { ...PING_HEADERS, ...TEXT_ONCE_HEADERS },
		});
		return liveStream(readRun(response, timer, signal), timer);
	}
}

export type RunStream = LiveStream<RunFrame>;

async function* readRun(...stream: Parameters<typeof readSse>): AsyncGenerator<RunFrame> {
	const step = new StepText();
	for await (const { id, data } of readSse(...stream)) {
		let event: RunEvent | undefined;
		try {
			event = runEventFrom(data);
		} catch (error) {
			// One bad frame is not worth a reconnect.
			console.warn("Skipping a run event that could not be read", error);
		}
		if (event) yield { seq: id ? Number(id) : undefined, event: step.restore(event) };
	}
}
