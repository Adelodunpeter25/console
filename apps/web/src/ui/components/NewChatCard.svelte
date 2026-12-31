<script lang="ts">
	import Icon from "./Icon.svelte";
	import { type ServerHandle, thinkingLevelLabel } from "$lib/index.ts";
	import { type ComposerMention, mentionKind } from "$lib/shared/composer/mentions.ts";
	import { detectTrigger } from "$lib/shared/composer/trigger.ts";
	import { isLargePaste } from "$lib/shared/composer/paste.ts";
	import type { Suggestion } from "$lib/index.ts";
	import AttachmentChip from "./AttachmentChip.svelte";
	import DropdownMenu, { type Choice } from "./DropdownMenu.svelte";
	import ChipMirror from "./ChipMirror.svelte";
	import MicButton from "./MicButton.svelte";
	import PlanStripes from "./PlanStripes.svelte";
	import Kbd from "./Kbd.svelte";
	import MenuChip from "./MenuChip.svelte";
	import ModelPicker from "./ModelPicker.svelte";
	import SuggestionList from "./SuggestionList.svelte";
	import { splitMentions } from "../utils/mentions.ts";
	import { useReadable } from "../utils/use-readable.svelte.ts";

	/** The card that starts a chat: where it works, which model, and the first prompt. */
	let {
		handle,
		onclose,
		onopen,
	}: { handle: ServerHandle; onclose: () => void; onopen: (sessionId: string) => void } = $props();

	const chat = $derived(handle.newChat);
	const composer = $derived(chat.composer);
	const draft = useReadable(() => chat.composer.state);
	const choices = useReadable(() => chat.choices);
	const sidebar = useReadable(() => handle.sessions);

	let area = $state<HTMLTextAreaElement>();
	let picker = $state<HTMLInputElement>();
	let suggestions = $state<{ items: Suggestion[]; trigger: { start: number; kind: string } }>();
	let searching = $state(false);
	/** Where the trigger Escape closed the popup for starts. */
	let dismissed: number | undefined;
	let active = $state(0);
	let drag = $state(false);
	let lookup: AbortController | undefined;

	const now = $derived(choices.current);
	const projects = $derived(sidebar.current?.projects ?? []);
	const project = $derived(projects.find(({ id }) => id === now?.projectId));
	const text = $derived(draft.current?.text ?? "");
	const planMode = $derived(now?.approvalMode === "plan-mode");
	const canCreate = $derived(!!text.trim() && !now?.submitting);
	const levels = $derived(chat.thinkingLevels);
	const level = $derived(now?.thinkingLevel ?? levels[0]);
	const segments = $derived(splitMentions(text, draft.current?.mentions ?? []));
	const chipStatus = (path: string) => draft.current?.uploads.get(path);

	const projectChoices = $derived<Choice[]>([
		...projects.map(({ id, name }) => ({ value: id, label: name })),
		{ value: "", label: "No project" },
	]);
	const branchChoices = $derived<Choice[]>([
		{ value: "mode:project", label: "Project branch" },
		{ value: "mode:new_worktree", label: "New worktree" },
		...(now?.branches ?? []).filter((b) => !b.remote).map((b) => ({ value: `branch:${b.name}`, label: b.name })),
	]);
	const baseChoices = $derived<Choice[]>([
		{ value: "", label: "Default branch" },
		...(now?.branches ?? []).map((b) => ({ value: b.name, label: b.name })),
	]);
	const levelChoices = $derived<Choice[]>(levels.map((value) => ({ value, label: thinkingLevelLabel(value) })));

	const branchLabel = $derived(
		now?.branchMode === "new_worktree"
			? "New worktree"
			: now?.branchMode === "from_branch" && now.branchName
				? now.branchName
				: (now?.branches.find((b) => b.current)?.name ?? "Project branch"),
	);
	const branchSelected = $derived(
		now?.branchMode === "from_branch" ? `branch:${now.branchName}` : `mode:${now?.branchMode ?? "project"}`,
	);

	function pickBranch(value: string) {
		if (value.startsWith("branch:")) chat.chooseBranchMode("from_branch", value.slice(7));
		else chat.chooseBranchMode(value === "mode:new_worktree" ? "new_worktree" : "project");
	}

	function grow() {
		if (!area) return;
		area.style.height = "auto";
		area.style.height = `${Math.min(Math.max(area.scrollHeight, 92), 320)}px`;
	}

	function removeChip(mention: ComposerMention) {
		const caret = composer.removeChip(mention);
		requestAnimationFrame(() => placeText(caret));
	}

	function placeText(caret: number) {
		if (!area) return;
		area.value = composer.state.get().text;
		area.setSelectionRange(caret, caret);
		grow();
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
		suggestions = { items: suggestions?.trigger.kind === trigger.kind ? suggestions.items : [], trigger };
		searching = true;
		try {
			const found = await chat.autocomplete(value, cursor, mine.signal);
			suggestions = found && { items: found.items, trigger: found.trigger };
			active = 0;
		} catch {
			// A newer word replaced this one; the list just closes.
		} finally {
			if (lookup === mine) searching = false;
		}
	}

	function input(event: Event & { currentTarget: HTMLTextAreaElement }) {
		const box = event.currentTarget;
		composer.input(box.value, box.selectionStart);
		grow();
		void suggest(box.value, box.selectionStart);
	}

	function choose(index: number) {
		const item = suggestions?.items[index];
		if (!item || !suggestions || !area) return;
		const caret = composer.insertChip(suggestions.trigger.start, area.selectionStart, item.chip);
		suggestions = undefined;
		requestAnimationFrame(() => {
			if (!area) return;
			area.value = composer.state.get().text;
			area.setSelectionRange(caret, caret);
			area.focus();
			grow();
		});
	}

	async function create() {
		if (!canCreate) return;
		const header = await chat.create();
		if (!header) return;
		onopen(header.id);
		onclose();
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
			if (event.key === "ArrowDown" || event.key === "ArrowUp") {
				event.preventDefault();
				active = (active + (event.key === "ArrowDown" ? 1 : -1) + count) % Math.max(count, 1);
				return;
			}
			if ((event.key === "Enter" || event.key === "Tab") && count) {
				event.preventDefault();
				return choose(active);
			}
			if (event.key === "Escape") {
				event.preventDefault();
				event.stopPropagation();
				dismissed = suggestions.trigger.start;
				return void (suggestions = undefined);
			}
		}
		if (event.key === "Tab" && event.shiftKey) {
			event.preventDefault();
			chat.chooseApprovalMode(planMode ? "full-access" : "plan-mode");
			return;
		}
		if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
			event.preventDefault();
			void create();
		}
	}

	async function attach(files: Iterable<File>) {
		const caret = await composer.addFiles(files, area?.selectionStart ?? text.length);
		if (!area) return;
		area.value = composer.state.get().text;
		area.setSelectionRange(caret, caret);
		grow();
	}

	function paste(event: ClipboardEvent) {
		const files = [...(event.clipboardData?.files ?? [])];
		if (files.length) {
			event.preventDefault();
			return void attach(files);
		}
		const pasted = event.clipboardData?.getData("text/plain") ?? "";
		if (!isLargePaste(pasted)) return;
		event.preventDefault();
		const box = event.currentTarget as HTMLTextAreaElement;
		const caret = composer.paste(pasted, box.selectionStart, box.selectionEnd);
		box.value = composer.state.get().text;
		box.setSelectionRange(caret, caret);
		grow();
	}

	$effect(() => {
		// The draft can change under the box: another device wrote it, or the card opened on an earlier one.
		if (area && area.value !== text) {
			area.value = text;
			grow();
		}
	});

	$effect(() => {
		area?.focus();
	});
</script>

<svelte:window onkeydown={(event) => event.key === "Escape" && !suggestions && onclose()} />

<div class="scrim" role="presentation" onmousedown={onclose}>
	<div
		class={["card", drag && "drag"]}
		role="dialog"
		aria-label="New chat"
		tabindex="-1"
		onmousedown={(event) => event.stopPropagation()}
		ondragover={(event) => { event.preventDefault(); drag = true; }}
		ondragleave={() => (drag = false)}
		ondrop={(event) => { event.preventDefault(); drag = false; void attach(event.dataTransfer?.files ?? []); }}
	>
		{#if planMode}<PlanStripes radius={12} />{/if}

		<div class="header">
			<DropdownMenu heading="Project" side="bottom" choices={projectChoices} selected={now?.projectId ?? ""} onchoose={(value) => chat.chooseProject(value || undefined)}>
				{#snippet trigger({ open })}
					<MenuChip label={project?.name ?? "No project"} selected={open} height={28}>
						{#snippet icon()}{#if project}<Icon name="folder" size={13} />{:else}<Icon name="x" size={13} />{/if}{/snippet}
					</MenuChip>
				{/snippet}
			</DropdownMenu>
			{#if project}
				<button type="button" class={["plain", now?.box && "on"]} onclick={() => chat.toggleBox()} aria-pressed={now?.box}>
					<Icon name="box" size={13} /> Own box
				</button>
				{#if !now?.box}
					<DropdownMenu side="bottom" choices={branchChoices} selected={branchSelected} onchoose={pickBranch}>
						{#snippet trigger({ open })}
							<MenuChip label={branchLabel} selected={open} height={28}>
								{#snippet icon()}<Icon name="git-branch" size={13} />{/snippet}
							</MenuChip>
						{/snippet}
					</DropdownMenu>
					{#if now?.branchMode === "new_worktree"}
						<DropdownMenu side="bottom" heading="Cut from" choices={baseChoices} selected={now.worktreeBase} onchoose={(value) => chat.chooseWorktreeBase(value)}>
							{#snippet trigger({ open })}
								<MenuChip label={now.worktreeBase || "Cut from default"} selected={open} height={28}>
									{#snippet icon()}<Icon name="git-branch" size={13} />{/snippet}
								</MenuChip>
							{/snippet}
						</DropdownMenu>
					{/if}
				{/if}
			{/if}
		</div>

		{#if (draft.current?.images.length ?? 0) || (draft.current?.mentions ?? []).some((m) => chipStatus(m.path))}
			<div class="chips">
				{#each draft.current?.images ?? [] as _image, index (index)}
					<AttachmentChip label="Image {index + 1}" onremove={() => composer.removeImage(index + 1)} />
				{/each}
				{#each (draft.current?.mentions ?? []).filter((m) => chipStatus(m.path)) as chip (chip.path)}
					<AttachmentChip label={chip.label} status={chipStatus(chip.path)} />
				{/each}
			</div>
		{/if}

		<div class="prompt">
			<textarea
				bind:this={area}
				rows="3"
				placeholder="What should we work on?"
				aria-label="Prompt"
				oninput={input}
				onkeydown={key}
				onpaste={paste}
				onblur={() => setTimeout(() => (suggestions = undefined), 120)}
			></textarea>
			<div class="mirror" aria-hidden="true">
				<ChipMirror text={text} mentions={draft.current?.mentions ?? []} uploads={draft.current?.uploads ?? new Map()} target={area} pictures={(draft.current?.images ?? []).map((image) => `data:${image.mimeType};base64,${image.data}`)} pasted={composer.pasted} onremove={removeChip} />
			</div>
			{#if suggestions && (suggestions.items.length || searching)}
				<div class="popup"><SuggestionList items={suggestions.items} {active} loading={searching} tall onpick={choose} /></div>
			{/if}
		</div>

		{#if now?.error}<p class="error" role="alert">{now.error}</p>{/if}

		<div class="footer">
			<button type="button" class="attach" aria-label="Attach files" title="Attach files" onclick={() => picker?.click()}><Icon name="plus" size={13} /></button>
			<input bind:this={picker} type="file" multiple hidden onchange={(e) => { void attach(e.currentTarget.files ?? []); e.currentTarget.value = ""; }} />
			<ModelPicker catalog={handle.catalog} selected={now?.model} onchoose={(model) => chat.chooseModel(model)} />
			{#if levels.length}
				<DropdownMenu heading="Thinking" choices={levelChoices} selected={level} onchoose={(value) => chat.chooseThinkingLevel(value as (typeof levels)[number])}>
					{#snippet trigger({ open })}<MenuChip label={level ? thinkingLevelLabel(level) : "Thinking"} selected={open} />{/snippet}
				</DropdownMenu>
			{/if}
			<span class="spacer"></span>
			<MicButton dictation={handle.dictation} {composer} ontext={placeText} />
			{#if now?.submitting}<span class="spin" aria-label="Creating"></span>{/if}
			<button type="button" class={["create", canCreate && "ready"]} disabled={!canCreate} onclick={create}>
				Create <span class="hint">↵</span>
			</button>
		</div>
	</div>
</div>

<style>
	.scrim {
		position: absolute;
		inset: 0;
		z-index: 40;
		display: flex;
		align-items: flex-start;
		justify-content: center;
		padding: 72px 64px 0 0;
		background: var(--backdrop);
	}

	.card {
		position: relative;
		isolation: isolate;
		width: 680px;
		max-width: calc(100% - 24px);
		border: 1px solid transparent;
		border-radius: 13px;
		background: var(--composer);
		box-shadow: 0 24px 64px rgba(0, 0, 0, 0.6);
		outline: 0;
		overflow: visible;
	}

	.drag {
		border-color: var(--accent);
	}

	.header {
		display: flex;
		align-items: center;
		gap: 8px;
		height: 44px;
		padding: 0 12px;
		border-bottom: 1px solid var(--border);
	}

	.plain {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 28px;
		padding: 0 8px;
		border: 0;
		border-radius: 7px;
		background: transparent;
		font-size: 11.5px;
		color: var(--text-secondary);
		cursor: pointer;
	}

	.plain:hover,
	.on {
		background: var(--hover);
	}

	.chips {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
		padding: 10px 14px 0;
	}

	.prompt {
		position: relative;
		min-height: 92px;
		padding: 10px 14px 6px;
	}

	textarea,
	.mirror {
		display: block;
		width: 100%;
		min-height: 76px;
		padding: 0;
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
		color: transparent;
		caret-color: var(--text);
	}

	.mirror {
		position: absolute;
		top: 10px;
		left: 14px;
		right: 14px;
		color: var(--text);
		pointer-events: none;
	}


	textarea::placeholder {
		color: var(--text-ghost);
	}

	.popup {
		position: absolute;
		top: calc(100% + 4px);
		left: 0;
		right: 0;
		z-index: 30;
	}

	.error {
		margin: 0;
		padding: 0 14px 6px;
		font-size: 11.5px;
		color: var(--danger);
	}

	.footer {
		display: flex;
		align-items: center;
		gap: 6px;
		padding: 6px 10px 10px;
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

	.spin {
		width: 13px;
		height: 13px;
		border: 2px solid var(--border-strong);
		border-top-color: var(--text-secondary);
		border-radius: 50%;
		animation: turn 0.8s linear infinite;
	}

	@keyframes turn {
		to {
			transform: rotate(360deg);
		}
	}

	.create {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 28px;
		padding: 0 12px;
		border: 0;
		border-radius: 7px;
		background: transparent;
		font-size: 12.5px;
		font-weight: 500;
		color: var(--text-tertiary);
		opacity: 0.4;
		cursor: default;
	}

	.ready {
		background: var(--text);
		color: var(--canvas);
		opacity: 1;
		cursor: pointer;
	}

	.hint {
		font-family: "Segoe UI Symbol", system-ui, sans-serif;
		font-size: 11px;
		opacity: 0.6;
	}
</style>
