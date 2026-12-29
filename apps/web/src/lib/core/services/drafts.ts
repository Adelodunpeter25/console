import { type JsonValue, toJson } from "@bufbuild/protobuf";
import type { Transport } from "$lib/core/transport.ts";
import { decode } from "$lib/core/types/common.ts";
import { type Draft, draftFrom, draftToWire } from "$lib/core/types/draft.ts";
import {
	ChatDraftSchema,
	ListDraftsResponseSchema,
	PutDraftResponseSchema,
} from "$lib/gen/console/v1/draft_pb";

/** Unsent prompts, shared by every device on the server. */
export class DraftService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	/** The chats that have a draft. */
	async list(): Promise<string[]> {
		const data = await this.#http.data("/api/drafts");
		return data ? decode(ListDraftsResponseSchema, data).sessionIds : [];
	}

	async get(sessionId: string): Promise<Draft | undefined> {
		const data = (await this.#http.data(path(sessionId))) as { draft?: JsonValue } | null;
		return data?.draft ? draftFrom(decode(ChatDraftSchema, data.draft)) : undefined;
	}

	/** `applied` is false when the server holds a newer draft, which it returns to adopt. */
	async put(
		sessionId: string,
		draft: Draft,
	): Promise<{ applied: boolean; draft: Draft | undefined }> {
		const body = toJson(ChatDraftSchema, draftToWire(sessionId, draft));
		const reply = decode(
			PutDraftResponseSchema,
			await this.#http.data(path(sessionId), { method: "PUT", body }),
		);
		return { applied: reply.applied, draft: reply.draft && draftFrom(reply.draft) };
	}

	async delete(sessionId: string) {
		await this.#http.envelope(path(sessionId), { method: "DELETE" });
	}
}

const path = (sessionId: string) => `/api/drafts/${encodeURIComponent(sessionId)}`;
