<script lang="ts">
	import Icon from "../components/Icon.svelte";
	import { type Catalog, type ChatController, thinkingLevelLabel } from "$lib/index.ts";
	import { formatModelName } from "$lib/shared/format.ts";
	import { detectTrigger } from "$lib/shared/composer/trigger.ts";
	import { imageNumber, mentionKind } from "$lib/shared/composer/mentions.ts";
	import { isLargePaste } from "$lib/shared/composer/paste.ts";
	import type { ServerHandle, Suggestion } from "$lib/index.ts";
	import type { ComposerMention } from "$lib/shared/composer/mentions.ts";
	import AttachmentChip from "../components/AttachmentChip.svelte";
	import DropdownMenu, { type Choice } from "../components/DropdownMenu.svelte";
	import MenuChip from "../components/MenuChip.svelte";
	import ChipMirror from "../components/ChipMirror.svelte";
	import ErrorBanner from "../components/ErrorBanner.svelte";
	import MicButton from "../components/MicButton.svelte";
	import PlanStripes from "../components/PlanStripes.svelte";
	import QueueCard from "../components/QueueCard.svelte";
	import QuestionCard from "../components/QuestionCard.svelte";
	import ModelPicker from "../components/ModelPicker.svelte";
	import SendButton from "../components/SendButton.svelte";
	import SuggestionList from "../components/SuggestionList.svelte";
	import { splitMentions } from "../utils/mentions.ts";
	import { useReadable } from "../utils/use-readable.svelte.ts";
	import { composerFocus } from "../utils/focus-composer.svelte.ts";

	let {
		chat,
		handle,
		catalog,
		inputRef = $bindable(),
		isActive = false,
	}: { chat: ChatController; handle: ServerHandle; catalog: Catalog; inputRef?: HTMLTextAreaElement; isActive?: boolean } = $props();

	const composer = $derived(chat.composer);
	const draft = useReadable(() => chat.composer.state);
	const run = useReadable(() => chat.run);
	const settings = useReadable(() => chat.settings.value);
	const queue = useReadable(() => chat.queue);
	const error = useReadable(() => chat.error);
	const launch = useReadable(() => chat.launch);
	const question = useReadable(() => chat.pendingQuestion);

	let focused = $state(false);
	let suggestions = $state<{ items: Suggestion[]; trigger: { start: number; kind: string; query: string } }>();
	/** A lookup is out for the word at the caret. */
	let searching = $state(false);
	/** Where the trigger Escape closed the popup for starts. */
	let dismissed: number | undefined;
	let active = $state(0);
	let picker = $state<HTMLInputElement>();
	let drag = $state(false);
	let lookup: AbortController | undefined;

	// mod+L moves the keyboard into the focused pane's composer, as the desktop binds.
	$effect(() => {
		const requested = composerFocus.requested;
		if (requested > 0 && isActive) inputRef?.focus();
	});

	const text = $derived(draft.current?.text ?? "");
	const status = $derived(run.current?.status ?? "idle");
	const running = $derived(status !== "idle");
	const hasDraft = $derived(!!draft.current && !composer.isEmpty);
	const planMode = $derived(settings.current?.approvalMode === "plan-mode");
	const model = $derived(settings.current?.model);
	const levels = $derived(chat.settings.thinkingLevels);
	const level = $derived(settings.current?.thinkingLevel ?? levels[0]);

	const levelChoices = $derived<Choice[]>(levels.map((value) => ({ value, label: thinkingLevelLabel(value) })));

	function input(event: Event & { currentTarget: HTMLTextAreaElement }) {
		const area = event.currentTarget;
		composer.input(area.value, area.selectionStart);
		grow(area);
		suggest(area.value, area.selectionStart);
	}

	function grow(area: HTMLTextAreaElement) {
		area.style.height = "auto";
		area.style.height = `${Math.min(area.scrollHeight, 220)}px`;
	}

	async function suggest(value: string, cursor: number) {
		lookup?.abort();
		const mine = (lookup = new AbortController());
		const trigger = detectTrigger(value, cursor);
		if (!trigger) {
			suggestions = undefined;
			searching = false;
			dismissed = undefined;
			return;
		}
		// Escape closes the popup for this word; it stays closed until the word changes to another trigger.
		if (dismissed === trigger.start) {
			suggestions = undefined;
			searching = false;
			return;
		}
		// The popup opens at once, with the rows it had, and says "Searching…" while it has none.
		suggestions = { items: suggestions?.trigger.kind === trigger.kind ? suggestions.items : [], trigger };
		searching = true;
		try {
			const found = await chat.autocomplete(value, cursor, mine.signal);
			suggestions = found && { items: found.items, trigger: found.trigger };
			active = 0;
		} catch {
			// A newer word replaced this one, or the server could not answer; the list just closes.
		} finally {
			if (lookup === mine) searching = false;
		}
	}

	function pick(index: number) {
		const item = suggestions?.items[index];
		const area = inputRef;
		if (!item || !suggestions || !area) return;
		const caret = composer.insertChip(suggestions.trigger.start, area.selectionStart, item.chip);
		suggestions = undefined;
		requestAnimationFrame(() => {
			area.value = composer.state.get().text;
			area.setSelectionRange(caret, caret);
			area.focus();
			grow(area);
		});
	}

	/** Shows dictated words in the box and puts the caret after them. */
	function placeText(caret: number) {
		const area = inputRef;
		if (!area) return;
		area.value = composer.state.get().text;
		area.setSelectionRange(caret, caret);
		grow(area);
	}

	function removeChip(mention: ComposerMention) {
		const caret = composer.removeChip(mention);
		requestAnimationFrame(() => placeText(caret));
	}

	function key(event: KeyboardEvent) {
		const area0 = event.currentTarget as HTMLTextAreaElement;
		if ((event.key === "Backspace" || event.key === "Delete") && area0.selectionStart === area0.selectionEnd) {
			const chip = composer.chipAtCaret(area0.selectionStart, event.key === "Delete");
			if (chip) {
				event.preventDefault();
				return removeChip(chip);
			}
		}
		if (suggestions) {
			const count = suggestions.items.length;
			if (event.key === "ArrowDown") return step(event, 1, count);
			if (event.key === "ArrowUp") return step(event, -1, count);
			if ((event.key === "Enter" || event.key === "Tab") && count) {
				event.preventDefault();
				return pick(active);
			}
			if (event.key === "Escape") {
				event.preventDefault();
				dismissed = suggestions.trigger.start;
				return void (suggestions = undefined);
			}
		}
		if (event.key === "Tab" && event.shiftKey) {
			// Flips between Plan and Full access, as on the desktop; the striped edge shows which.
			event.preventDefault();
			chat.settings.setApprovalMode(planMode ? "full-access" : "plan-mode");
			return;
		}
		if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
			event.preventDefault();
			send(event.metaKey || event.ctrlKey);
		}
	}

	function step(event: KeyboardEvent, by: number, count: number) {
		event.preventDefault();
		active = (active + by + count) % Math.max(count, 1);
	}

	function send(steer = false) {
		if (!hasDraft) return;
		chat.send({ steer });
		suggestions = undefined;
		if (inputRef) {
			inputRef.value = "";
			grow(inputRef);
		}
	}

	async function attach(files: Iterable<File>) {
		const area = inputRef;
		const caret = await composer.addFiles(files, area?.selectionStart ?? text.length);
		if (!area) return;
		area.value = composer.state.get().text;
		area.setSelectionRange(caret, caret);
		grow(area);
	}

	function paste(event: ClipboardEvent) {
		const files = [...(event.clipboardData?.files ?? [])];
		if (files.length) {
			event.preventDefault();
			void attach(files);
			return;
		}
		const pasted = event.clipboardData?.getData("text/plain") ?? "";
		const area = event.currentTarget as HTMLTextAreaElement;
		// A large paste becomes a chip, so the box does not fill with it.
		if (!isLargePaste(pasted)) return;
		event.preventDefault();
		const caret = composer.paste(pasted, area.selectionStart, area.selectionEnd);
		area.value = composer.state.get().text;
		area.setSelectionRange(caret, caret);
		grow(area);
	}

	function drop(event: DragEvent) {
		event.preventDefault();
		drag = false;
		void attach(event.dataTransfer?.files ?? []);
	}

	$effect(() => {
		// The text may change under the box: a draft from another device, a cited reply, a restored message.
		const area = inputRef;
		if (area && area.value !== text) {
			area.value = text;
			grow(area);
		}
	});

	const segments = $derived(splitMentions(text, draft.current?.mentions ?? []));
	let scrolled = $state(0);

	const chipStatus = (path: string) => draft.current?.uploads.get(path);
	const removable = $derived((draft.current?.mentions ?? []).filter((m) => mentionKind(m.path) === "image" || chipStatus(m.path)));
</script>

<div class="dock">
	<div class="column">
		{#if launch.current?.state === "failed"}
			<ErrorBanner
				message={`${launch.current.box ? "Box" : "Worktree"} launch failed: ${launch.current.error}`}
				actions={[
					{ label: "Retry", onclick: () => void chat.retryLaunch() },
					{ label: "Discard", onclick: () => void chat.discardLaunch() },
				]}
			/>
		{:else if launch.current?.state === "provisioning"}
			<p class="stripe">{launch.current.box ? "Creating box…" : "Creating worktree…"}</p>
		{/if}
		{#if error.current}
			<ErrorBanner message={error.current} ondismiss={chat.dismissError} />
		{/if}
		{#if (queue.current ?? []).length}
			<div class="queue">
				{#each queue.current ?? [] as card (card.id)}
					<QueueCard prompt={card} onedit={() => chat.editQueued(card.id)} ondelete={() => chat.removeQueued(card.id)} onsteer={() => chat.steer(card.id)} />
				{/each}
			</div>
		{/if}
		{#if question.current}
			<QuestionCard
				question={question.current}
				onanswer={(answer) => chat.answer(question.current?.requestId ?? "", answer)}
				onskip={() => chat.answer(question.current?.requestId ?? "", "")}
			/>
		{/if}

		<div class="wrap">
			{#if suggestions && (suggestions.items.length || searching)}
				<div class="popup"><SuggestionList items={suggestions.items} {active} loading={searching} onpick={pick} /></div>
			{/if}
			<div
				class={["card", focused && "focused", running && "running", drag && "drag"]}
				role="group"
				ondragover={(e) => { e.preventDefault(); drag = true; }}
				ondragleave={() => (drag = false)}
				ondrop={drop}
			>
				{#if planMode}<PlanStripes radius={12} />{/if}

				{#if (draft.current?.images.length ?? 0) || removable.length}
					<div class="chips">
						{#each draft.current?.images ?? [] as _image, index (index)}
							<AttachmentChip label="Image {index + 1}" onremove={() => composer.removeImage(index + 1)} />
						{/each}
						{#each (draft.current?.mentions ?? []).filter((m) => chipStatus(m.path)) as chip (chip.path)}
							<AttachmentChip label={chip.label} status={chipStatus(chip.path)} />
						{/each}
					</div>
				{/if}

				<div class="field">
				<textarea
					bind:this={inputRef}
					onscroll={(e) => (scrolled = e.currentTarget.scrollTop)}
					rows="1"
					placeholder={running ? "Add a follow-up…" : "Ask anything…"}
					aria-label="Message"
					spellcheck="true"
					oninput={input}
					onkeydown={key}
					onpaste={paste}
					onfocus={() => (focused = true)}
					onblur={() => { focused = false; setTimeout(() => (suggestions = undefined), 120); }}
				></textarea>
					<div class="mirror" aria-hidden="true" style:transform="translateY(-{scrolled}px)">
						<ChipMirror text={text} mentions={draft.current?.mentions ?? []} uploads={draft.current?.uploads ?? new Map()} target={inputRef} pictures={(draft.current?.images ?? []).map((image) => `data:${image.mimeType};base64,${image.data}`)} pasted={composer.pasted} onremove={removeChip} />
					</div>
				</div>

				<div class="bar">
					<button type="button" class="attach" aria-label="Attach files" title="Attach files" onclick={() => picker?.click()}>
						<Icon name="plus" size={13} />
					</button>
					<input bind:this={picker} type="file" multiple hidden onchange={(e) => { void attach(e.currentTarget.files ?? []); e.currentTarget.value = ""; }} />

					<ModelPicker {catalog} selected={model} onchoose={(next) => chat.settings.setModel(next)} />

					{#if levels.length}
						<DropdownMenu
							heading="Thinking"
							choices={levelChoices}
							selected={level}
							onchoose={(value) => chat.settings.setThinkingLevel(value as (typeof levels)[number])}
						>
							{#snippet trigger({ open })}<MenuChip label={level ? thinkingLevelLabel(level) : "Thinking"} selected={open} />{/snippet}
						</DropdownMenu>
					{/if}


					<span class="spacer"></span>
					<MicButton dictation={handle.dictation} {composer} ontext={placeText} />
					<SendButton
						mode={status === "sending" ? "sending" : running ? "running" : "ready"}
						enabled={hasDraft}
						onsend={() => send()}
						onstop={() => chat.abort()}
					/>
				</div>
			</div>
		</div>
	</div>
</div>

<style>
	.dock {
		padding: 4px 20px 9px;
		background: var(--chat-canvas);
	}

	.column {
		width: 768px;
		max-width: 100%;
		margin: 0 auto;
		display: flex;
		flex-direction: column;
		gap: 8px;
	}

	.wrap {
		position: relative;
	}

	.popup {
		position: absolute;
		left: 0;
		right: 0;
		bottom: calc(100% + 6px);
		z-index: 30;
	}

	.card {
		position: relative;
		isolation: isolate;
		overflow: hidden;
		padding: 10px 0;
		/* The border is there for the accent states; at rest it is clear, so the card reads as a flat surface. */
		border: 1px solid transparent;
		border-radius: 13px;
		background: var(--composer);
		box-shadow: 0 1px 2px rgba(0, 0, 0, 0.4);
	}

	.focused {
		border-color: var(--accent);
	}

	.running {
		border-color: rgba(226, 121, 91, 0.32);
	}

	.drag {
		border-color: var(--accent);
		background: #111;
	}

	.chips {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
		padding: 0 12px 7px;
	}

	.field {
		position: relative;
		overflow: hidden;
	}

	textarea,
	.mirror {
		display: block;
		width: 100%;
		min-height: 36px;
		max-height: 220px;
		padding: 2px 12px;
		border: 0;
		font: inherit;
		font-size: 14px;
		line-height: 1.55;
		white-space: pre-wrap;
		overflow-wrap: break-word;
	}

	textarea {
		position: relative;
		outline: 0;
		resize: none;
		background: transparent;
		/* The mirror paints the text, so the chips can be drawn in their own colour. */
		color: transparent;
		caret-color: var(--text);
	}

	.mirror {
		position: absolute;
		inset: 0 0 auto 0;
		color: var(--text);
		pointer-events: none;
	}

	textarea::placeholder {
		color: var(--text-ghost);
	}

	.bar {
		display: flex;
		align-items: center;
		gap: 4px;
		margin-top: 8px;
		padding: 0 10px;
	}

	.attach {
		display: flex;
		padding: 5px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--text-tertiary);
		cursor: pointer;
	}

	.attach:hover {
		background: var(--hover);
	}

	.spacer {
		flex: 1;
	}

	.stripe {
		margin: 0;
		padding: 7px 10px;
		border: 1px solid var(--border);
		border-radius: 6px;
		background: var(--composer);
		font-size: 11.5px;
		color: var(--text-secondary);
	}

	.queue {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 6px;
	}

</style>
