import type { Transport } from "$lib/core/transport.ts";
import { decode, decodeList } from "$lib/core/types/common.ts";
import {
	AssistFileSearchResponseSchema,
	SlashCommandInfoSchema,
} from "$lib/gen/console/v1/assist_pb";

export type SlashCommand = { name: string; description: string; builtin: boolean };

export type FileMatch = { relativePath: string; absolutePath: string; isDir: boolean };

/** Suggestions for the composer. */
export class AssistService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	/** Built-in commands and the skills the chat's folder offers. */
	async commands(sessionId?: string, signal?: AbortSignal): Promise<SlashCommand[]> {
		const data = await this.#http.data(assistPath(sessionId, "commands"), { signal });
		return decodeList(SlashCommandInfoSchema, data).map(({ name, description, builtin }) => ({
			name,
			description,
			builtin,
		}));
	}

	async files(
		query: string,
		scope: { sessionId?: string; root?: string },
		signal?: AbortSignal,
	): Promise<FileMatch[]> {
		const params = new URLSearchParams({ q: query, includeDirs: "true" });
		if (scope.root) params.set("root", scope.root);
		const url = `${assistPath(scope.sessionId, "search")}?${params}`;
		const response = decode(AssistFileSearchResponseSchema, await this.#http.data(url, { signal }));
		return response.items.map(({ relativePath, absolutePath, isDir }) => ({
			relativePath,
			absolutePath,
			isDir,
		}));
	}
}

const assistPath = (sessionId: string | undefined, part: string) =>
	sessionId ? `/api/assist/${encodeURIComponent(sessionId)}/${part}` : `/api/assist/${part}`;
