<script lang="ts">
	import { Paperclip, Plus, X } from "@lucide/svelte";
	import { APPROVAL_MODES, type Catalog, type ChatController, thinkingLevelLabel } from "$lib/index.ts";
	import { formatModelName } from "$lib/shared/format.ts";
	import { imageNumber, mentionKind } from "$lib/shared/composer/mentions.ts";
	import type { Suggestion } from "$lib/index.ts";
	import AttachmentChip from "../components/AttachmentChip.svelte";
	import DropdownMenu, { type Choice } from "../components/DropdownMenu.svelte";
	import MenuChip from "../components/MenuChip.svelte";
	import ProviderIcon from "../components/ProviderIcon.svelte";
	import SendButton from "../components/SendButton.svelte";
	import SuggestionList from "../components/SuggestionList.svelte";
	import { splitMentions } from "../utils/mentions.ts";
	import { useReadable } from "../utils/use-readable.svelte.ts";

	let {
		chat,
		catalog,
		inputRef = $bindable(),
	}: { chat: ChatController; catalog: Catalog; inputRef?: HTMLTextAreaElement } = $props();

	const composer = $derived(chat.composer);
	const draft = useReadable(() => chat.composer.state);
	const run = useReadable(() => chat.run);
	const settings = useReadable(() => chat.settings.value);
	const providers = useReadable(() => catalog.providers);
	const queue = useReadable(() => chat.queue);
	const error = useReadable(() => chat.error);

	let focused = $state(false);
	let suggestions = $state<{ items: Suggestion[]; trigger: { start: number; kind: string; query: string } }>();
	let active = $state(0);
	let picker = $state<HTMLInputElement>();
	let drag = $state(false);
	let lookup: AbortController | undefined;

	const text = $derived(draft.current?.text ?? "");
	const status = $derived(run.current?.status ?? "idle");
	const running = $derived(status !== "idle");
	const hasDraft = $derived(!!draft.current && !composer.isEmpty);
	const planMode = $derived(settings.current?.approvalMode === "plan-mode");
	const model = $derived(settings.current?.model);
	const levels = $derived(chat.settings.thinkingLevels);
	const level = $derived(settings.current?.thinkingLevel ?? levels[0]);

	const modelChoices = $derived<Choice[]>(
		(providers.current ?? []).flatMap((provider) =>
			provider.models.map((info) => ({ value: `${provider.name}:${info.id}`, label: formatModelName(info.id), hint: provider.displayName })),
		),
	);
	const levelChoices = $derived<Choice[]>(levels.map((value) => ({ value, label: thinkingLevelLabel(value) })));
	const modeChoices: Choice[] = APPROVAL_MODES.map(({ value, label, description }) => ({ value, label, hint: description }));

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
		lookup = new AbortController();
		try {
			const found = await chat.autocomplete(value, cursor, lookup.signal);
			suggestions = found && { items: found.items, trigger: found.trigger };
			active = 0;
		} catch {
			// A newer word replaced this one, or the server could not answer; the list just closes.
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

	function key(event: KeyboardEvent) {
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
				return void (suggestions = undefined);
			}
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
		if (pasted.split("\n").length < 30 && pasted.length < 4000) return;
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
		{#if error.current}
			<p class="error" role="alert">
				{error.current}
				<button type="button" aria-label="Dismiss" onclick={chat.dismissError}><X size={12} /></button>
			</p>
		{/if}
		{#if (queue.current ?? []).length}
			<div class="queue">
				{#each queue.current ?? [] as card (card.id)}
					<div class="queued">
						<span class="queued-text">{card.displayText || card.prompt}</span>
						<button type="button" onclick={() => chat.steer(card.id)}>Run now</button>
						<button type="button" onclick={() => chat.editQueued(card.id)}>Edit</button>
						<button type="button" aria-label="Remove" onclick={() => chat.removeQueued(card.id)}><X size={12} /></button>
					</div>
				{/each}
			</div>
		{/if}

		<div class="wrap">
			{#if suggestions}
				<div class="popup"><SuggestionList items={suggestions.items} {active} onpick={pick} /></div>
			{/if}
			<div
				class={["card", focused && "focused", running && "running", drag && "drag"]}
				role="group"
				ondragover={(e) => { e.preventDefault(); drag = true; }}
				ondragleave={() => (drag = false)}
				ondrop={drop}
			>
				{#if planMode}<span class="stripes" aria-hidden="true"></span>{/if}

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
					<div class="mirror" aria-hidden="true" style:transform="translateY(-{scrolled}px)">
						{#each segments as segment, index (index)}{#if segment.type === "chip"}<mark>{segment.label}</mark>{:else}{segment.text}{/if}{/each}
					</div>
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
				</div>

				<div class="bar">
					<button type="button" class="attach" aria-label="Attach files" title="Attach files" onclick={() => picker?.click()}>
						<Plus size={13} />
					</button>
					<input bind:this={picker} type="file" multiple hidden onchange={(e) => { void attach(e.currentTarget.files ?? []); e.currentTarget.value = ""; }} />

					<DropdownMenu
						heading="Model"
						choices={modelChoices}
						selected={model ? `${model.provider}:${model.modelId}` : undefined}
						onchoose={(value) => { const [provider, ...rest] = value.split(":"); chat.settings.setModel({ provider, modelId: rest.join(":") }); }}
					>
						{#snippet trigger({ open })}
							<MenuChip label={model ? formatModelName(model.modelId) : "Select Model"} selected={open}>
								{#snippet icon()}<ProviderIcon provider={model?.provider ?? ""} size={13} />{/snippet}
							</MenuChip>
						{/snippet}
					</DropdownMenu>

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

					<DropdownMenu
						heading="Approval"
						choices={modeChoices}
						selected={settings.current?.approvalMode}
						onchoose={(value) => chat.settings.setApprovalMode(value as "plan-mode" | "full-access")}
					>
						{#snippet trigger({ open })}
							<MenuChip label={planMode ? "Plan" : "Full access"} selected={open} />
						{/snippet}
					</DropdownMenu>

					<span class="spacer"></span>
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
		border: 1px solid var(--border-strong);
		border-radius: 10px;
		background: var(--raised);
		box-shadow: 0 12px 32px rgba(0, 0, 0, 0.5);
	}

	.card {
		position: relative;
		overflow: hidden;
		padding: 10px 0;
		border: 1px solid var(--border-strong);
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

	.stripes {
		position: absolute;
		inset: 0;
		pointer-events: none;
		background: repeating-linear-gradient(135deg, rgba(226, 121, 91, 0.24) 0 1.5px, transparent 1.5px 7px);
		mask-image: linear-gradient(to bottom, #000 0, transparent 6px);
		-webkit-mask-image: linear-gradient(to bottom, #000 0, transparent 6px);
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
		color: var(--text);
	}

	.mirror {
		position: absolute;
		inset: 0 0 auto 0;
		color: transparent;
		pointer-events: none;
	}

	mark {
		border-radius: 5px;
		background: rgba(226, 121, 91, 0.22);
		color: transparent;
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

	.error {
		display: flex;
		align-items: center;
		gap: 8px;
		margin: 0;
		padding: 0 6px;
		font-size: 11.5px;
		color: var(--danger);
	}

	.error button,
	.queued button {
		border: 0;
		background: transparent;
		color: var(--text-tertiary);
		cursor: pointer;
	}

	.queue {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}

	.queued {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 6px 10px;
		border: 1px solid var(--border);
		border-radius: 9px;
		font-size: 12px;
		color: var(--text-secondary);
	}

	.queued-text {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
</style>
