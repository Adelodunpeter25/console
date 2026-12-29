import { sleep } from "$lib/core/abort.ts";
import { errorText, replyWasLost } from "$lib/core/errors.ts";
import type { RunService } from "$lib/core/services/run.ts";
import { type Readable, Store } from "$lib/core/store.ts";
import { type ImageAttachment, resolveDisplay } from "$lib/core/types/agent.ts";
import type { RunPrompt } from "$lib/core/types/events.ts";
import type { QueuedPrompt } from "$lib/core/types/session.ts";

const QUEUE_ATTEMPTS = 4;

/** The prompts waiting behind the current run; each runs after the one before it. */
export class PromptQueue {
	readonly #runs: RunService;
	readonly #sessionId: string;
	readonly #fail: (message: string) => void;
	readonly #cards = new Store<readonly QueuedPrompt[]>([]);
	/** Cards the server has not confirmed, with the prompt each stands for. */
	readonly #local = new Map<string, RunPrompt>();
	/** Posts under way, by local card; each resolves to the server's id for it. */
	readonly #sending = new Map<string, Promise<string | undefined>>();
	/** Every id the server has listed, to tell a prompt that already left the queue. */
	readonly #seen = new Set<string>();
	#count = 0;

	constructor(runs: RunService, sessionId: string, fail: (message: string) => void) {
		this.#runs = runs;
		this.#sessionId = sessionId;
		this.#fail = fail;
	}

	get cards(): Readable<readonly QueuedPrompt[]> {
		return this.#cards;
	}

	get isEmpty() {
		return !this.#cards.get().length;
	}

	/** Takes the server's list; cards still on their way there stay below it. */
	setFromServer(queue: readonly QueuedPrompt[]) {
		for (const { id } of queue) this.#seen.add(id);
		this.#cards.set([...queue, ...this.#cards.get().filter(({ id }) => this.#local.has(id))]);
	}

	/**
	 * Shows a prompt as queued and hands it to the server once its pictures are
	 * uploaded. `sent` rejects when the server does not take it; the card then
	 * stays until `drop`, as the only copy of the text.
	 */
	add(prompt: RunPrompt, pictures: Promise<ImageAttachment[] | undefined>) {
		this.#count += 1;
		const id = `queued-${this.#count}`;
		this.#local.set(id, prompt);
		this.#cards.update((cards) => [...cards, cardFrom(id, prompt)]);
		const sent = this.#send(id, prompt, pictures).finally(() => this.#sending.delete(id));
		this.#sending.set(
			id,
			sent.catch(() => undefined),
		);
		return { id, sent };
	}

	/** Takes a card off the queue, on the server too. */
	async remove(id: string): Promise<QueuedPrompt | undefined> {
		const card = this.#take(id);
		if (!card || this.#local.delete(id)) return card;
		if (await this.#delete(id)) return card;
		this.#putBack(card);
		return undefined;
	}

	/** Forgets a card whose prompt went back into the composer. */
	drop(id: string) {
		this.#local.delete(id);
		this.#take(id);
	}

	/** Runs a queued prompt next. `isRunning` tells whether the chat still runs. */
	async steer(cardId: string, isRunning: () => boolean) {
		const sending = this.#sending.get(cardId);
		const id = sending ? await sending : cardId;
		const card = id && this.#take(id);
		if (!card) return;
		const prompt = this.#local.get(id);
		this.#local.delete(id);
		try {
			if (prompt) await this.#runs.steer(this.#sessionId, prompt);
			else await this.#runs.steerQueued(this.#sessionId, id);
		} catch (error) {
			this.#fail(`Unable to steer run: ${errorText(error)}`);
			// It may have run already, and a stale card would run it twice.
			if (!isRunning()) return;
			if (prompt) this.#local.set(id, prompt);
			this.#putBack(card);
		}
	}

	async #send(
		localId: string,
		prompt: RunPrompt,
		pictures: Promise<ImageAttachment[] | undefined>,
	) {
		const ready = { ...prompt, attachments: await pictures };
		if (this.#local.has(localId)) this.#local.set(localId, ready);
		const queued = await this.#post(ready);
		const removed = !this.#local.delete(localId);
		const shown = this.#cards.get().some(({ id }) => id === queued.id);
		// Listed once and missing now: it has started already.
		const started = this.#seen.has(queued.id) && !shown;
		this.#cards.update((cards) => {
			const rest = cards.filter(({ id }) => id !== localId);
			return removed || started || shown ? rest : [...rest, queued];
		});
		// Its card was removed while the prompt was on its way.
		if (removed) await this.#delete(queued.id);
		return queued.id;
	}

	#take(id: string): QueuedPrompt | undefined {
		const card = this.#cards.get().find((queued) => queued.id === id);
		if (card) this.#cards.update((cards) => cards.filter((queued) => queued !== card));
		return card;
	}

	#putBack(card: QueuedPrompt) {
		this.#cards.update((cards) =>
			cards.some(({ id }) => id === card.id) ? cards : [card, ...cards],
		);
	}

	async #delete(id: string): Promise<boolean> {
		try {
			await this.#runs.removeQueued(this.#sessionId, id);
			return true;
		} catch (error) {
			this.#fail(`Queued message not removed, so it may still run. (${errorText(error)})`);
			return false;
		}
	}

	async #post(prompt: RunPrompt) {
		for (let attempt = 1; ; attempt += 1) {
			try {
				return await this.#runs.queue(this.#sessionId, prompt);
			} catch (error) {
				const canRepeat =
					attempt < QUEUE_ATTEMPTS &&
					replyWasLost(error) &&
					(await this.#runs.supportsResend().catch(() => false));
				if (!canRepeat) throw error;
				await sleep(2 ** attempt * 500);
			}
		}
	}
}

const cardFrom = (id: string, prompt: RunPrompt): QueuedPrompt => {
	const { contextFiles = [], attachments = [], annotations = [] } = prompt;
	return {
		id,
		prompt: prompt.prompt,
		displayText: resolveDisplay(prompt.prompt, contextFiles).displayText,
		contextFiles,
		attachments,
		annotations,
		modelId: prompt.modelId,
		provider: prompt.provider,
		approvalMode: prompt.approvalMode,
		createdAt: Date.now(),
	};
};
