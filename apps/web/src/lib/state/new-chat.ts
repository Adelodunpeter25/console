import { errorText } from "$lib/core/errors.ts";
import type { Branch } from "$lib/core/services/git.ts";
import { type Readable, Store } from "$lib/core/store.ts";
import type { ApprovalMode } from "$lib/core/types/common.ts";
import type { Draft, FloatingChoices } from "$lib/core/types/draft.ts";
import type { SelectedModel, ThinkingLevel } from "$lib/core/types/model.ts";
import type { SessionHeader } from "$lib/core/types/session.ts";
import { Autocomplete } from "./autocomplete.ts";
import { Composer } from "./composer.ts";
import type { ServerHandle } from "./server.ts";

/** The draft of the new-chat card; the server keeps one per account under this key. */
export const NEW_CHAT_KEY = "__floating__";

export type BranchMode = FloatingChoices["branchMode"];

export type NewChatChoices = {
	/** Undefined means no project. */
	projectId?: string;
	box: boolean;
	branchMode: BranchMode;
	/** The branch to check out when `branchMode` is `from_branch`. */
	branchName: string;
	/** The branch a new worktree is cut from; empty means the default. */
	worktreeBase: string;
	model?: SelectedModel;
	thinkingLevel?: ThinkingLevel;
	approvalMode: ApprovalMode;
	branches: readonly Branch[];
	submitting: boolean;
	error?: string;
};

const FIRST: NewChatChoices = {
	box: false,
	branchMode: "project",
	branchName: "",
	worktreeBase: "",
	approvalMode: "plan-mode",
	branches: [],
	submitting: false,
};

/**
 * The card that starts a chat: a project and where to work in it, a model, and the first
 * prompt. Its text and picks are a draft on the server, so the card comes back as it was left.
 */
export class NewChat {
	readonly composer: Composer;
	readonly #handle: ServerHandle;
	readonly #choices = new Store<NewChatChoices>(FIRST);
	readonly #autocomplete: Autocomplete;
	#branchesFor?: string;

	constructor(handle: ServerHandle) {
		this.#handle = handle;
		const { client, catalog } = handle;
		this.composer = new Composer({
			sessionId: NEW_CHAT_KEY,
			uploadId: "unsent",
			runs: client.runs,
			drafts: client.drafts,
			fail: (error) => this.#set({ error }),
			floating: () => this.#floating(),
			onadopt: (draft) => this.#restore(draft),
		});
		this.#autocomplete = new Autocomplete({
			assist: client.assist,
			// A chat that does not exist yet has no folder, so files are looked up in the project.
			sessionId: "",
			sessions: () => [],
			providers: () => catalog.providers.get(),
			root: () => this.#project()?.path,
		});
		void this.composer.pull().then(() => this.#fillDefaults());
	}

	get choices(): Readable<NewChatChoices> {
		return this.#choices;
	}

	/** Suggestions for the word at the caret, with files looked up in the chosen project. */
	autocomplete = (text: string, cursor: number, signal?: AbortSignal) =>
		this.#autocomplete.suggest(text, cursor, signal);

	chooseProject(projectId: string | undefined) {
		this.#set({ projectId, box: false, branchMode: "project", branchName: "", worktreeBase: "", branches: [] });
		void this.#loadBranches();
		this.composer.noteEdited();
	}

	toggleBox() {
		this.#set({ box: !this.#choices.get().box });
		this.composer.noteEdited();
	}

	chooseBranchMode(branchMode: BranchMode, branchName = "") {
		this.#set({ branchMode, branchName, worktreeBase: "" });
		this.composer.noteEdited();
	}

	chooseWorktreeBase(worktreeBase: string) {
		this.#set({ worktreeBase });
		this.composer.noteEdited();
	}

	chooseModel(model: SelectedModel) {
		this.#set({ model, thinkingLevel: undefined });
		this.composer.noteEdited();
	}

	chooseThinkingLevel(thinkingLevel: ThinkingLevel) {
		this.#set({ thinkingLevel });
		this.composer.noteEdited();
	}

	chooseApprovalMode(approvalMode: ApprovalMode) {
		this.#set({ approvalMode });
		this.composer.noteEdited();
	}

	/** The levels the chosen model knows; empty when it has none. */
	get thinkingLevels(): readonly ThinkingLevel[] {
		const { model } = this.#choices.get();
		return (model && this.#handle.catalog.model(model)?.thinkingLevels) ?? [];
	}

	/** Starts the chat with the prompt. Resolves to the new chat, or nothing when it could not be made. */
	async create(): Promise<SessionHeader | undefined> {
		const state = this.#choices.get();
		if (state.submitting) return undefined;
		const submission = this.composer.take();
		if (!submission) return undefined;
		this.#set({ submitting: true, error: undefined });
		const project = this.#project();
		const session = {
			cwd: project?.path,
			projectId: project?.id,
			modelId: state.model?.modelId,
			provider: state.model?.provider,
			approvalMode: state.approvalMode,
			thinkingLevel: state.thinkingLevel,
		};
		const prompt = {
			prompt: submission.prompt,
			contextFiles: submission.contextFiles,
			modelId: state.model?.modelId,
			provider: state.model?.provider,
			approvalMode: state.approvalMode,
			thinkingLevel: state.thinkingLevel,
			attachments: submission.images.map(({ data, mimeType }) => ({ data, mimeType })),
		};
		try {
			const wantsBranch = project && state.branchMode === "from_branch" && state.branchName && !state.box;
			if (wantsBranch && state.branches.find((branch) => branch.current)?.name !== state.branchName) {
				await this.#handle.client.git.checkout(project.path, state.branchName).catch((error) => {
					throw new Error(`Unable to switch to ${state.branchName}: ${errorText(error)}`);
				});
			}
			let header: SessionHeader;
			if (project && state.box) {
				header = await this.#handle.startProvisionedChat(session, prompt, { box: true });
			} else if (project && state.branchMode === "new_worktree") {
				header = await this.#handle.startProvisionedChat(session, prompt, {
					worktree: { baseBranch: state.worktreeBase },
				});
			} else {
				header = await this.#handle.startChat(session, prompt);
			}
			this.#set({ submitting: false });
			await this.#handle.client.drafts.delete(NEW_CHAT_KEY).catch(() => {});
			return header;
		} catch (error) {
			this.composer.putBack(submission);
			this.#set({ submitting: false, error: errorText(error) });
			return undefined;
		}
	}

	dismissError = () => this.#set({ error: undefined });

	#project() {
		const { projectId } = this.#choices.get();
		return projectId ? this.#handle.sessions.projects.find(({ id }) => id === projectId) : undefined;
	}

	#floating(): FloatingChoices {
		const state = this.#choices.get();
		return {
			projectId: state.projectId ?? "",
			branchMode: state.branchMode,
			branchName: state.branchName,
			worktreeBase: state.worktreeBase,
			provider: state.model?.provider ?? "",
			modelId: state.model?.modelId ?? "",
			thinkingLevel: state.thinkingLevel ?? "",
			approvalMode: state.approvalMode,
			serverId: this.#handle.id,
			box: state.box,
		};
	}

	/** Takes the picks of a draft, but only those that still exist on this server. */
	#restore({ floating }: Draft) {
		if (!floating) return;
		const known = this.#handle.sessions.projects.some(({ id }) => id === floating.projectId);
		const model = floating.modelId ? { provider: floating.provider, modelId: floating.modelId } : undefined;
		this.#set({
			projectId: known ? floating.projectId : undefined,
			box: known && floating.box,
			branchMode: known ? floating.branchMode : "project",
			branchName: known ? floating.branchName : "",
			worktreeBase: known ? floating.worktreeBase : "",
			model: model && this.#handle.catalog.model(model) ? model : undefined,
			thinkingLevel: (floating.thinkingLevel || undefined) as ThinkingLevel | undefined,
			approvalMode: floating.approvalMode === "full-access" ? "full-access" : "plan-mode",
		});
		void this.#loadBranches();
	}

	/** A card nobody has picked on starts from the first project and the first favourite model. */
	#fillDefaults() {
		const state = this.#choices.get();
		if (state.projectId === undefined && !this.composer.state.get().text) {
			const [first] = this.#handle.sessions.projects;
			if (first) this.chooseProject(first.id);
		}
		if (!state.model) {
			const [favourite] = this.#handle.catalog.favorites.get();
			if (favourite && this.#handle.catalog.model(favourite)) this.#set({ model: favourite });
		}
	}

	async #loadBranches() {
		const project = this.#project();
		this.#branchesFor = project?.id;
		if (!project) return this.#set({ branches: [] });
		try {
			const { branches } = await this.#handle.client.git.branches(project.path);
			if (this.#branchesFor === project.id) this.#set({ branches });
		} catch {
			if (this.#branchesFor === project.id) this.#set({ branches: [] });
		}
	}

	#set(change: Partial<NewChatChoices>) {
		this.#choices.update((state) => ({ ...state, ...change }));
	}
}
