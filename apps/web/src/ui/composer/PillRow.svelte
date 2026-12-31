<script lang="ts">
	import Icon from "../components/Icon.svelte";
	import type { ChatController } from "$lib/index.ts";
	import ChangesPill from "../components/ChangesPill.svelte";
	import ContextMenu, { type MenuEntry } from "../components/ContextMenu.svelte";
	import Pill from "../components/Pill.svelte";
	import PillPopover from "../components/PillPopover.svelte";
	import { useReadable } from "../utils/use-readable.svelte.ts";

	let { chat, onedit }: { chat: ChatController; onedit: (text: string) => void } = $props();

	const changes = useReadable(() => chat.changes);
	const work = useReadable(() => chat.backgroundWork);
	const subagents = useReadable(() => chat.subagents);
	const run = useReadable(() => chat.run);
	const suggestions = useReadable(() => chat.chips);

	let picked = $state<string>();
	/** The chip under the pointer, with where it sits: a copy floats over it to show its whole text. */
	let hovering = $state<{ label: string; left: number; top: number; width: number }>();

	$effect(() => {
		void chips;
		hovering = undefined;
	});

	function hover(event: PointerEvent, label: string) {
		const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
		hovering = { label, left: box.left, top: box.top, width: box.width };
	}

	const shells = $derived((work.current ?? []).filter((w) => w.kind === "shell" && w.status === "running"));
	const agents = $derived(subagents.current ?? []);
	const summary = $derived(changes.current?.summary);
	const drawable = $derived(!!summary && summary.files > 0 && (summary.additions > 0 || summary.deletions > 0));
	const chips = $derived(run.current && run.current.status !== "idle" ? [] : suggestions.current ?? []);
	const agentRunning = $derived(agents.some((a) => a.status === "running"));

	const statusLabel = (status: string) => (status === "running" ? "Running" : status === "completed" ? "Done" : status === "aborted" ? "Aborted" : "Error");
	const chosen = $derived(agents.find((a) => a.id === picked));

	const chipMenu = (text: string): MenuEntry[] => [
		{ label: "Send", icon: "arrow-up", onselect: () => chat.sendText(text) },
		{ label: "Edit Before Sending", icon: "pencil", onselect: () => onedit(text) },
	];
</script>

{#if drawable || shells.length || agents.length || chips.length}
	<div class="row">
		{#if drawable && summary}<ChangesPill {summary} />{/if}

		{#if agents.length}
			<PillPopover icon="bot" title="SUBAGENTS" counter={String(agents.length)}>
				{#snippet trigger()}
					<Pill><span class={["glyph", agentRunning && "lit"]}><Icon name="bot" size={13} /></span>{agents.length} {agents.length === 1 ? "subagent" : "subagents"}</Pill>
				{/snippet}
				{#if chosen}
					<div class="detail">
						<button type="button" class="back" onclick={() => (picked = undefined)}><Icon name="arrow-left" size={12} />{chosen.name || "Subagent"}</button>
						<span class={["state", chosen.status === "running" ? "run" : chosen.status === "completed" ? "ok" : "bad"]}><Icon name="bot" size={12} />{statusLabel(chosen.status)}</span>
						<span class="label">PROMPT</span>
						<p>{chosen.prompt.trim() || "(No prompt)"}</p>
						{#if chosen.error?.trim()}<span class="label bad">ERROR</span><p class="bad">{chosen.error}</p>{/if}
					</div>
				{:else}
					{#each agents as agent (agent.id)}
						<button type="button" class="item" onclick={() => (picked = agent.id)}>
							<span class={["glyph", agent.status === "running" ? "lit" : agent.status !== "completed" && "bad"]}><Icon name="bot" size={13} /></span>
							<span class="name">{agent.name || "Subagent"}</span>
							<span class={["status", agent.status !== "running" && agent.status !== "completed" && "bad"]}>{statusLabel(agent.status)}</span>
						</button>
					{/each}
				{/if}
			</PillPopover>
		{/if}

		{#if shells.length}
			<PillPopover icon="terminal" title="SHELLS" counter={String(shells.length)}>
				{#snippet trigger()}
					<Pill><span class="glyph lit"><Icon name="terminal" size={13} /></span>{shells.length} {shells.length === 1 ? "shell" : "shells"}</Pill>
				{/snippet}
				{#each shells as shell (shell.id)}
					<div class="item static">
						<span class="name mono">{shell.metadata.command ?? shell.summary ?? shell.id}</span>
						<button type="button" class="stop" aria-label="Stop shell" onclick={() => chat.cancelBackgroundWork(shell.id)}><Icon name="x" size={12} /></button>
					</div>
				{/each}
			</PillPopover>
		{/if}

		{#each chips as chip, index (index)}
			<ContextMenu items={() => chipMenu(chip.prompt)}>
				<button type="button" class="chip" onpointerenter={(event) => hover(event, chip.label)} onpointerleave={() => (hovering = undefined)} onclick={() => { hovering = undefined; chat.sendText(chip.prompt); }}>
					<span class="badge"><Icon name="arrow-up" size={12} /></span>
					<span class="chip-text">{chip.label}</span>
				</button>
			</ContextMenu>
		{/each}
	</div>
{/if}

{#if hovering}
	<span class="chip float" style:left="{hovering.left}px" style:top="{hovering.top}px" style:min-width="{hovering.width}px">
		<span class="badge"><Icon name="arrow-up" size={12} /></span>
		<span class="chip-text">{hovering.label}</span>
	</span>
{/if}

<style>
	.row {
		display: flex;
		align-items: center;
		gap: 8px;
		overflow-x: auto;
		scrollbar-width: none;
	}

	.glyph {
		display: flex;
		color: var(--text-tertiary);
	}

	.lit {
		color: var(--accent);
	}

	.bad {
		color: var(--danger);
	}

	.chip {
		display: flex;
		flex: none;
		align-items: center;
		gap: 7px;
		max-width: 260px;
		height: 31px;
		padding: 0 10px 0 4px;
		border: 0;
		border-radius: 999px;
		background: var(--raised);
		color: var(--text-secondary);
		font-size: 12px;
		font-weight: 500;
		cursor: pointer;
	}

	/* The tint is translucent, so it is laid over the opaque surface instead of mixed into it. */
	.chip:hover,
	.float {
		background: linear-gradient(var(--overlay-strong), var(--overlay-strong)), var(--raised);
	}

	/* Lies over the chip it copies and takes no clicks, so the chip underneath keeps them. */
	.float {
		position: fixed;
		z-index: 30;
		max-width: 560px;
		pointer-events: none;
	}

	.badge {
		display: flex;
		flex: none;
		align-items: center;
		justify-content: center;
		width: 20px;
		height: 20px;
		border-radius: 50%;
		background: var(--accent);
		color: var(--on-inverse);
	}

	.chip-text {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.item {
		display: flex;
		align-items: center;
		gap: 8px;
		width: 100%;
		padding: 6px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		text-align: left;
		cursor: pointer;
	}

	.item:hover {
		background: var(--hover);
	}

	.static {
		cursor: default;
	}

	.name {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 12.5px;
		color: var(--text);
	}

	.mono {
		font-family: var(--font-mono);
		font-size: 11.5px;
	}

	.status {
		font-size: 11px;
		color: var(--text-tertiary);
	}

	.stop {
		display: flex;
		padding: 4px;
		border: 0;
		border-radius: 4px;
		background: transparent;
		color: var(--text-tertiary);
		cursor: pointer;
	}

	.stop:hover {
		background: var(--danger-soft);
		color: var(--danger);
	}

	.detail {
		display: flex;
		flex-direction: column;
		gap: 8px;
		padding: 6px;
	}

	.back {
		display: flex;
		align-items: center;
		gap: 4px;
		align-self: flex-start;
		padding: 2px 4px;
		border: 0;
		border-radius: 4px;
		background: transparent;
		font-size: 11.5px;
		font-weight: 500;
		color: var(--text);
		cursor: pointer;
	}

	.state {
		display: flex;
		align-items: center;
		gap: 6px;
		font-size: 11.5px;
		font-weight: 500;
	}

	.run {
		color: var(--accent);
	}

	.ok {
		color: var(--success);
	}

	.label {
		font-size: 10.5px;
		font-weight: 600;
		color: var(--text-tertiary);
	}

	p {
		margin: 0;
		font-size: 12px;
		line-height: 1.4;
		white-space: pre-wrap;
	}
</style>
