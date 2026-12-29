<script lang="ts">
	import { ArrowLeft, ArrowUp, Bot, Pencil, Terminal, X } from "@lucide/svelte";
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
	const suggestions = useReadable(() => chat.suggestions);

	let picked = $state<string>();

	const shells = $derived((work.current ?? []).filter((w) => w.kind === "shell" && w.status === "running"));
	const agents = $derived(subagents.current ?? []);
	const summary = $derived(changes.current?.summary);
	const drawable = $derived(!!summary && summary.files > 0 && (summary.additions > 0 || summary.deletions > 0));
	const chips = $derived(suggestions.current ?? []);
	const agentRunning = $derived(agents.some((a) => a.status === "running"));

	const statusLabel = (status: string) => (status === "running" ? "Running" : status === "completed" ? "Done" : status === "aborted" ? "Aborted" : "Error");
	const chosen = $derived(agents.find((a) => a.id === picked));

	const chipMenu = (text: string): MenuEntry[] => [
		{ label: "Send", icon: ArrowUp, onselect: () => chat.sendText(text) },
		{ label: "Edit Before Sending", icon: Pencil, onselect: () => onedit(text) },
	];
</script>

{#if drawable || shells.length || agents.length || chips.length}
	<div class="row">
		{#if drawable && summary}<ChangesPill {summary} />{/if}

		{#if agents.length}
			<PillPopover icon={Bot} title="SUBAGENTS" counter={String(agents.length)}>
				{#snippet trigger()}
					<Pill><span class={["glyph", agentRunning && "lit"]}><Bot size={13} /></span>{agents.length} {agents.length === 1 ? "subagent" : "subagents"}</Pill>
				{/snippet}
				{#if chosen}
					<div class="detail">
						<button type="button" class="back" onclick={() => (picked = undefined)}><ArrowLeft size={12} />{chosen.name || "Subagent"}</button>
						<span class={["state", chosen.status === "running" ? "run" : chosen.status === "completed" ? "ok" : "bad"]}><Bot size={12} />{statusLabel(chosen.status)}</span>
						<span class="label">PROMPT</span>
						<p>{chosen.prompt.trim() || "(No prompt)"}</p>
						{#if chosen.error?.trim()}<span class="label bad">ERROR</span><p class="bad">{chosen.error}</p>{/if}
					</div>
				{:else}
					{#each agents as agent (agent.id)}
						<button type="button" class="item" onclick={() => (picked = agent.id)}>
							<span class={["glyph", agent.status === "running" ? "lit" : agent.status !== "completed" && "bad"]}><Bot size={13} /></span>
							<span class="name">{agent.name || "Subagent"}</span>
							<span class={["status", agent.status !== "running" && agent.status !== "completed" && "bad"]}>{statusLabel(agent.status)}</span>
						</button>
					{/each}
				{/if}
			</PillPopover>
		{/if}

		{#if shells.length}
			<PillPopover icon={Terminal} title="SHELLS" counter={String(shells.length)}>
				{#snippet trigger()}
					<Pill><span class="glyph lit"><Terminal size={13} /></span>{shells.length} {shells.length === 1 ? "shell" : "shells"}</Pill>
				{/snippet}
				{#each shells as shell (shell.id)}
					<div class="item static">
						<span class="name mono">{shell.metadata.command ?? shell.summary ?? shell.id}</span>
						<button type="button" class="stop" aria-label="Stop shell" onclick={() => chat.cancelBackgroundWork(shell.id)}><X size={12} /></button>
					</div>
				{/each}
			</PillPopover>
		{/if}

		{#each chips as text, index (index)}
			<ContextMenu items={() => chipMenu(text)}>
				<button type="button" class="chip" title={text} onclick={() => chat.sendText(text)}>
					<span class="badge"><ArrowUp size={12} /></span>
					<span class="chip-text">{text}</span>
				</button>
			</ContextMenu>
		{/each}
	</div>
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

	.chip:hover {
		background: color-mix(in srgb, var(--raised), rgba(225, 228, 232, 0.09));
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
