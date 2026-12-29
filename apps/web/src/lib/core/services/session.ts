import { fromBinary } from "@bufbuild/protobuf";
import { sleep } from "$lib/core/abort.ts";
import { HttpError, replyWasLost } from "$lib/core/errors.ts";
import type { Transport } from "$lib/core/transport.ts";
import { toolCallFrom, toolResultFrom } from "$lib/core/types/agent.ts";
import { decode, decodeList } from "$lib/core/types/common.ts";
import { contextFrom, type RunPrompt } from "$lib/core/types/events.ts";
import {
	bootstrapFrom,
	type CreateSession,
	fileChangeFrom,
	type SessionHeader,
	type SessionListItem,
	type SessionPrompt,
	sessionHeaderFrom,
	sessionListItemFrom,
	type TurnsPage,
	turnsPageFrom,
	type UpdateSession,
} from "$lib/core/types/session.ts";
import { ContextSnapshotSchema } from "$lib/gen/console/v1/event_pb";
import { ToolCallSchema, ToolResultSchema } from "$lib/gen/console/v1/message_pb";
import {
	SessionBootstrapResponseSchema,
	SessionFileChangeDiffSchema,
	SessionFileChangeSchema,
	SessionHeaderSchema,
	SessionListItemSchema,
	SessionMessagesPageSchema,
} from "$lib/gen/console/v1/session_pb";

const LAUNCH_ATTEMPTS = 4;

/** How long the server may keep saving a finished run before its page is taken as it is. */
const SETTLE_WAIT_MS = 180_000;
const SETTLE_DELAY_MAX_MS = 8000;

/** Pages of 100 rows, from a server that does not report `hasMore`. */
const LIST_PAGE = 100;

export type SessionList = {
	items: SessionListItem[];
	/** Event-bus position when the list was built; open the bus from here. */
	seq?: bigint;
	hasMore: boolean;
};

export type SessionFilter = {
	cwd?: string;
	projectId?: string;
	query?: string;
	onlyDeleted?: boolean;
};

const path = (id: string, rest = "") => `/api/sessions/${encodeURIComponent(id)}${rest}`;

export class SessionService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	async list(filter: SessionFilter = {}, signal?: AbortSignal): Promise<SessionList> {
		const query = new URLSearchParams(
			Object.entries(filter).flatMap(([key, value]) => (value ? [[key, String(value)]] : [])),
		);
		const { data, seq, hasMore } = await this.#http.envelope(
			`/api/sessions${query.size ? `?${query}` : ""}`,
			{ signal },
		);
		const items = decodeList(SessionListItemSchema, data).map(sessionListItemFrom);
		return { items, seq, hasMore: hasMore ?? items.length >= LIST_PAGE };
	}

	async header(id: string, signal?: AbortSignal): Promise<SessionHeader> {
		return this.#header(path(id, "/header"), { signal });
	}

	/** Everything a freshly opened chat shows, in one request. */
	async bootstrap(id: string, signal?: AbortSignal) {
		const bytes = await this.#http.protobuf(path(id, "/bootstrap?lazy=scripts,changes"), {
			signal,
		});
		return bootstrapFrom(fromBinary(SessionBootstrapResponseSchema, bytes));
	}

	/** The newest `limit` turns, or the ones before a cursor. */
	async turns(
		id: string,
		page: { limit?: number; before?: number } = {},
		signal?: AbortSignal,
	): Promise<TurnsPage> {
		const query = new URLSearchParams({ lazy: "scripts" });
		if (page.limit !== undefined) query.set("limit", String(page.limit));
		if (page.before !== undefined) query.set("before", String(page.before));
		const bytes = await this.#http.protobuf(path(id, `?${query}`), { signal });
		return turnsPageFrom(fromBinary(SessionMessagesPageSchema, bytes));
	}

	/**
	 * The newest `limit` turns once the server has saved a finished run. Until
	 * then only the small header is asked for, ever less often.
	 */
	async settledTurns(id: string, limit: number, signal?: AbortSignal): Promise<TurnsPage> {
		// The final status is written just after the stream's end event.
		await sleep(300, signal);
		const deadline = Date.now() + SETTLE_WAIT_MS;
		let delay = 500;
		for (;;) {
			const last = Date.now() >= deadline;
			try {
				const page = await this.turns(id, { limit }, signal);
				if (last || page.header.status !== "working") return page;
			} catch (error) {
				if (last || signal?.aborted) throw error;
			}
			while (Date.now() < deadline) {
				await sleep(delay, signal);
				delay = Math.min(delay * 2, SETTLE_DELAY_MAX_MS);
				const header = await this.header(id, signal).catch(() => undefined);
				if (header && header.status !== "working") break;
			}
		}
	}

	/** An attachment the transcript names as `ref:<id>`. */
	image = (id: string, ref: string, signal?: AbortSignal) =>
		this.#http.bytes(path(id, `/images/${encodeURIComponent(ref)}`), { signal });

	/** Every user prompt of the chat, oldest first. */
	async prompts(id: string): Promise<SessionPrompt[]> {
		return ((await this.#http.data(path(id, "/prompts"))) ?? []) as SessionPrompt[];
	}

	async suggestions(id: string): Promise<string[]> {
		return ((await this.#http.data(path(id, "/suggestions"))) ?? []) as string[];
	}

	async context(id: string, signal?: AbortSignal) {
		return contextFrom(
			decode(ContextSnapshotSchema, await this.#http.data(path(id, "/context"), { signal })),
		);
	}

	/** Files the chat changed, without their diffs. */
	async changes(id: string, signal?: AbortSignal) {
		const data = await this.#http.data(path(id, "/changes?includeDiff=false"), { signal });
		return decodeList(SessionFileChangeSchema, data).map(fileChangeFrom);
	}

	async changeDiff(id: string, file: string, turnIndex: number) {
		const query = new URLSearchParams({ path: file, turnIndex: String(turnIndex) });
		const data = await this.#http.data(path(id, `/changes/diff?${query}`));
		return decode(SessionFileChangeDiffSchema, data).parsedDiff;
	}

	/** The whole body of a tool result that a page left out or shortened. */
	async toolResult(id: string, messageId: string, callId: string) {
		return toolResultFrom(
			decode(ToolResultSchema, await this.#http.data(toolPath(id, messageId, "results", callId))),
		);
	}

	/** A tool call with the arguments that a page left out. */
	async toolCall(id: string, messageId: string, callId: string) {
		return toolCallFrom(
			decode(ToolCallSchema, await this.#http.data(toolPath(id, messageId, "calls", callId))),
		);
	}

	create(session: CreateSession): Promise<SessionHeader> {
		return this.#header("/api/sessions", {
			method: "POST",
			body: { ...session, projectId: session.projectId ?? null },
			slow: true,
		});
	}

	/**
	 * Creates a chat and starts its first run in one request. The id is chosen
	 * here, so a launch whose reply was lost can be found, or sent again without
	 * making a second chat.
	 */
	async launch(session: CreateSession, prompt: RunPrompt): Promise<SessionHeader> {
		const id = crypto.randomUUID();
		const body = {
			...session,
			projectId: session.projectId ?? null,
			id,
			prompt: { ...prompt, clientMessageId: id },
		};
		for (let attempt = 1; ; attempt += 1) {
			try {
				return await this.#header("/api/sessions/with-prompt", {
					method: "POST",
					body,
					slow: !!prompt.attachments?.length,
				});
			} catch (error) {
				if (!replyWasLost(error)) throw error;
				const created = await this.header(id).catch(() => undefined);
				if (created) return created;
				if (attempt >= LAUNCH_ATTEMPTS) throw error;
			}
			await sleep(2 ** attempt * 1000);
		}
	}

	/**
	 * Starts a chat in its own worktree or box. The server creates the chat now and
	 * prepares the folder and runs the prompt in the background; the header says so
	 * until it is done.
	 */
	launchProvisioned(
		session: CreateSession,
		prompt: RunPrompt,
		kind: { box: true } | { worktree: { baseBranch?: string } },
	): Promise<SessionHeader> {
		const isBox = "box" in kind;
		const body = {
			...session,
			projectId: session.projectId ?? null,
			...(isBox ? {} : { worktree: { branch: "", baseBranch: kind.worktree.baseBranch ?? "" } }),
			prompt: { ...prompt, attachments: prompt.attachments?.map(({ data, mimeType }) => ({ data, mimeType })) },
		};
		return this.#header(`/api/sessions/with-${isBox ? "box" : "worktree"}`, {
			method: "POST",
			body,
			slow: !!prompt.attachments?.length,
		});
	}

	/** Runs a failed worktree or box launch again from what the server kept of it. */
	async retryLaunch(id: string, box: boolean) {
		await this.#http.envelope(path(id, `/with-${box ? "box" : "worktree"}/retry`), { method: "POST" });
	}

	update = (id: string, change: UpdateSession) =>
		this.#header(path(id), { method: "PATCH", body: change });

	/** A new chat with this one's history up to and including `messageId`. */
	fork = (id: string, messageId: string) =>
		this.#header(path(id, "/fork"), { method: "POST", body: { messageId }, slow: true });

	settle = (id: string) => this.#post(id, "/settle");
	unsettle = (id: string) => this.#post(id, "/unsettle");
	/** `until` is an absolute time in milliseconds. */
	snooze = (id: string, until: number) => this.#post(id, "/snooze", { until });
	unsnooze = (id: string) => this.#post(id, "/unsnooze");
	markUnread = (id: string) => this.#post(id, "/unread");
	restore = (id: string) => this.#post(id, "/restore");

	/** Returns the header as it stands after the read, when the server sends it. */
	async markRead(id: string): Promise<SessionHeader | undefined> {
		const data = await this.#http.data(path(id, "/read"), { method: "POST" });
		return data && typeof data === "object" && "id" in data
			? sessionHeaderFrom(decode(SessionHeaderSchema, data))
			: undefined;
	}

	/** Moves the chat to the trash. */
	async delete(id: string) {
		await this.#http.envelope(path(id), { method: "DELETE" });
	}

	async deletePermanently(id: string) {
		await this.#http.envelope(path(id, "/permanent"), { method: "DELETE" });
	}

	async #post(id: string, action: string, body?: unknown) {
		await this.#http.envelope(path(id, action), { method: "POST", body });
	}

	async #header(url: string, options: Parameters<Transport["data"]>[1]) {
		const data = await this.#http.data(url, options);
		if (!data) throw new HttpError(500, "The server sent no session.");
		return sessionHeaderFrom(decode(SessionHeaderSchema, data));
	}
}

const toolPath = (id: string, messageId: string, part: string, callId: string) =>
	path(id, `/messages/${encodeURIComponent(messageId)}/${part}/${encodeURIComponent(callId)}`);
