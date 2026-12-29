import type { AssistService, FileMatch, SlashCommand } from "$lib/core/services/assist.ts";
import type { ModelInfo, ProviderInfo } from "$lib/core/types/model.ts";
import type { SessionListItem } from "$lib/core/types/session.ts";
import {
	type Chip,
	chatChip,
	fileChip,
	modelChip,
	skillChip,
} from "$lib/shared/composer/mentions.ts";
import { type ComposerTrigger, detectTrigger, slugifyTitle } from "$lib/shared/composer/trigger.ts";
import { baseName } from "$lib/shared/path.ts";

const MAX_ITEMS = 80;

/** One row of the list, with the chip that choosing it inserts. */
export type Suggestion = { chip: Chip } & (
	| { kind: "slash"; command: SlashCommand }
	| { kind: "file"; file: FileMatch }
	| { kind: "chat"; session: SessionListItem }
	| { kind: "model"; model: ModelInfo }
);

export type AutocompleteSources = {
	assist: AssistService;
	sessionId: string;
	sessions(): readonly SessionListItem[];
	providers(): readonly ProviderInfo[];
	/** Where files are looked up when there is no chat yet. */
	root?(): string | undefined;
};

/** Suggestions for the `/`, `@`, `$` or `#` word at the caret. */
export class Autocomplete {
	readonly #sources: AutocompleteSources;
	#commands?: Promise<SlashCommand[]>;

	constructor(sources: AutocompleteSources) {
		this.#sources = sources;
	}

	/**
	 * Resolves to nothing when no trigger is at the caret. Abort `signal` when the
	 * text changes, so a slow answer never replaces a newer one.
	 */
	async suggest(
		text: string,
		cursor: number,
		signal?: AbortSignal,
	): Promise<{ trigger: ComposerTrigger; items: Suggestion[] } | undefined> {
		const trigger = detectTrigger(text, cursor);
		if (!trigger) return undefined;
		const items = await this.#items(trigger, signal);
		signal?.throwIfAborted();
		return { trigger, items: items.slice(0, MAX_ITEMS) };
	}

	async #items({ kind, query }: ComposerTrigger, signal?: AbortSignal): Promise<Suggestion[]> {
		const { assist, sessionId, sessions, providers } = this.#sources;
		switch (kind) {
			case "slash":
				return matchingCommands(await this.#loadCommands(), query);
			case "file": {
				const root = this.#sources.root?.();
				const files = await assist.files(query, sessionId ? { sessionId } : { root }, signal);
				return files.map((file) => ({ kind, file, chip: fileChip(mentionPath(file)) }));
			}
			case "chat":
				return matchingChats(siblings(sessions(), sessionId), query);
			case "model":
				return matchingModels(providers(), query);
		}
	}

	#loadCommands(): Promise<SlashCommand[]> {
		this.#commands ??= this.#sources.assist.commands(this.#sources.sessionId).catch((error) => {
			this.#commands = undefined;
			throw error;
		});
		return this.#commands;
	}
}

function mentionPath({ relativePath, absolutePath, isDir }: FileMatch) {
	const path = relativePath || baseName(absolutePath) || absolutePath;
	return isDir && !path.endsWith("/") ? `${path}/` : path;
}

function matchingCommands(commands: readonly SlashCommand[], query: string): Suggestion[] {
	const wanted = query.toLowerCase();
	return commands
		.filter(
			({ name, description }) =>
				name.toLowerCase().startsWith(wanted) || description.toLowerCase().includes(wanted),
		)
		.map((command) => ({ kind: "slash", command, chip: skillChip(command.name) }));
}

function matchingModels(providers: readonly ProviderInfo[], query: string): Suggestion[] {
	const wanted = query.toLowerCase();
	return providers.flatMap(({ name, models }) =>
		models
			.filter(({ id }) => id.toLowerCase().includes(wanted) || name.toLowerCase().includes(wanted))
			.map((model): Suggestion => ({ kind: "model", model, chip: modelChip(model.id, name) })),
	);
}

/** The chats a `$` reference can name: the same project, or the same folder without one. */
function siblings(all: readonly SessionListItem[], sessionId: string): SessionListItem[] {
	const current = all.find(({ id }) => id === sessionId);
	if (!current) return [];
	const { projectId, cwd } = current;
	return all.filter(
		(session) =>
			session.id !== sessionId &&
			(projectId ? session.projectId === projectId : cwd !== "" && session.cwd === cwd),
	);
}

function matchingChats(chats: readonly SessionListItem[], query: string): Suggestion[] {
	const wanted = slugifyTitle(query);
	return chats
		.flatMap((session) => {
			const slug = session.slug || slugifyTitle(session.title);
			const score = chatScore(session, slug, wanted);
			return score === undefined ? [] : [{ session, slug, score }];
		})
		.sort((a, b) => b.score - a.score || (a.session.title < b.session.title ? -1 : 1))
		.map(({ session, slug }) => ({ kind: "chat", session, chip: chatChip(slug || session.id) }));
}

function chatScore({ id, title }: SessionListItem, slug: string, wanted: string) {
	const name = title.toLowerCase();
	if (!wanted) return 0;
	if (slug.startsWith(wanted)) return 3;
	if (id.toLowerCase().startsWith(wanted)) return 2;
	if (name.startsWith(wanted)) return 1;
	return slug.includes(wanted) || name.includes(wanted) ? 0 : undefined;
}
