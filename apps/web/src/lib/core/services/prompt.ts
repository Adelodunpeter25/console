import type { Transport } from "$lib/core/transport.ts";
import { decodeList } from "$lib/core/types/common.ts";
import { type SavedPrompt, savedPromptFrom } from "$lib/core/types/prompt.ts";
import { PromptSchema } from "$lib/gen/console/v1/prompt_pb";

export class PromptService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	async list(): Promise<SavedPrompt[]> {
		return decodeList(PromptSchema, await this.#http.data("/api/prompts")).map(savedPromptFrom);
	}
}
