import { errorText } from "$lib/core/errors.ts";
import type { SessionService } from "$lib/core/services/session.ts";
import { type Readable, Store } from "$lib/core/store.ts";
import { type ApprovalMode, approvalModeFrom } from "$lib/core/types/common.ts";
import type { SelectedModel, ThinkingLevel } from "$lib/core/types/model.ts";
import type { SessionHeader, UpdateSession } from "$lib/core/types/session.ts";
import type { Catalog } from "./catalog.ts";

export type ChatSettingsValue = {
	/** Unset until the chat has loaded. */
	model?: SelectedModel;
	approvalMode: ApprovalMode;
	/** Unset means the model's own default. */
	thinkingLevel?: ThinkingLevel;
};

/** What the next prompt of one chat runs with. Changes are saved on the chat at once. */
export class ChatSettings {
	readonly #sessions: SessionService;
	readonly #sessionId: string;
	readonly #catalog: Catalog;
	readonly #fail: (message: string) => void;
	readonly #value = new Store<ChatSettingsValue>({ approvalMode: "plan-mode" });
	/** Changes on their way to the server; a header read meanwhile does not have them. */
	#saving = 0;

	constructor(
		sessions: SessionService,
		sessionId: string,
		catalog: Catalog,
		fail: (message: string) => void,
	) {
		this.#sessions = sessions;
		this.#sessionId = sessionId;
		this.#catalog = catalog;
		this.#fail = fail;
	}

	get value(): Readable<ChatSettingsValue> {
		return this.#value;
	}

	/** The levels the chosen model knows; empty when it has none. */
	get thinkingLevels(): readonly ThinkingLevel[] {
		const { model } = this.#value.get();
		return (model && this.#catalog.model(model)?.thinkingLevels) ?? [];
	}

	apply({ provider, modelId, approvalMode, thinkingLevel }: SessionHeader) {
		if (this.#saving) return;
		this.#value.set({
			model: modelId ? { provider, modelId } : undefined,
			approvalMode: approvalModeFrom(approvalMode),
			thinkingLevel,
		});
	}

	/** Notes a mode the server has already switched to. */
	noteApprovalMode(mode: string) {
		this.#value.update((value) => ({ ...value, approvalMode: approvalModeFrom(mode) }));
	}

	setModel = (model: SelectedModel) => this.#save({ model }, model);

	setApprovalMode = (approvalMode: ApprovalMode) => this.#save({ approvalMode }, { approvalMode });

	setThinkingLevel = (thinkingLevel: ThinkingLevel) =>
		this.#save({ thinkingLevel }, { thinkingLevel });

	async #save(change: Partial<ChatSettingsValue>, update: UpdateSession) {
		const before = this.#value.get();
		this.#value.set({ ...before, ...change });
		this.#saving += 1;
		try {
			const header = await this.#sessions.update(this.#sessionId, update);
			this.#saving -= 1;
			this.apply(header);
		} catch (error) {
			this.#saving -= 1;
			if (!this.#saving) this.#value.set(before);
			this.#fail(`Unable to update session settings: ${errorText(error)}`);
		}
	}
}
