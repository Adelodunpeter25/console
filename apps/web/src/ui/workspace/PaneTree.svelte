<script lang="ts">
	import type { Layout } from "$lib/state/layout.ts";
	import type { Project, ServerHandle } from "$lib/index.ts";
	import { leaves, tabId, type WorkspaceNode } from "$lib/state/workspace.ts";
	import { useReadable } from "../utils/use-readable.svelte.ts";
	import { drag, endDrag, hover } from "./drag.svelte.ts";
	import Pane from "./Pane.svelte";
	import TabBar from "./TabBar.svelte";
	import Icon from "../components/Icon.svelte";
	import PaneTree from "./PaneTree.svelte";

	let {
		node,
		layout,
		projects,
		handle,
		chatCwd,
		onopen,
	}: {
		node: WorkspaceNode;
		layout: Layout;
		projects: readonly Project[];
		handle?: ServerHandle;
		/** The working directory of the chat shown, when one is. */
		chatCwd?: string;
		onopen?: (sessionId: string, cwd?: string) => void;
	} = $props();

	const ws = useReadable(() => layout.state);
	const focused = $derived(ws.current?.activePaneId);
	// The project the working tabs act on: the picked one, the chat's, or the only project there is.
	const cwd = $derived(ws.current?.cwd ?? chatCwd ?? projects[0]?.path);

	const isLeaf = $derived(node.type === "leaf");
	const leaf = $derived(node.type === "leaf" ? node : undefined);
	const isActive = $derived(isLeaf && focused === node.id);
	const dim = $derived(isLeaf && focused !== undefined && !isActive);

	let resizing = $state(false);

	/** Drags the divider: percentages from the pointer's share of the container. */
	function startResize(event: PointerEvent, splitId: string) {
		if (event.button !== 0 || node.type !== "split") return;
		resizing = true;
		const target = event.currentTarget as HTMLElement;
		const container = target.parentElement!;
		const horizontal = node.direction === "horizontal";
		const extent = Math.max(100, horizontal ? container.getBoundingClientRect().width : container.getBoundingClientRect().height);
		const move = (moveEvent: PointerEvent) => {
			const at = horizontal ? moveEvent.clientX - container.getBoundingClientRect().left : moveEvent.clientY - container.getBoundingClientRect().top;
			layout.resizeSplit(splitId, (at / extent) * 100);
		};
		const stop = () => {
			resizing = false;
			window.removeEventListener("pointermove", move);
			window.removeEventListener("pointerup", stop);
		};
		window.addEventListener("pointermove", move);
		window.addEventListener("pointerup", stop);
	}

	function drop(zone: "left" | "right" | "centre") {
		const carried = drag.tab;
		const from = drag.fromPaneId;
		endDrag();
		if (!carried || !isLeaf) return;
		if (zone === "centre") layout.moveTabToPane(carried, from, node.id);
		else layout.splitForDrop(node.id, zone, carried);
	}

	const zoneHover = (zone: "left" | "right" | "centre") =>
		hover.paneId === node.id && hover.zone === zone;
	// The close-pane button only exists when there is something to close, as the desktop draws it.
	const canClosePane = $derived(ws.current ? leaves(ws.current.root).length > 1 : false);
</script>

{#if isLeaf && leaf}
	<section
		class="leaf"
		class:dim
		onmousedown={() => layout.state.get().activePaneId !== leaf.id && layout.selectPane(leaf.id)}
		ondragover={(event) => {
			if (!drag.tab) return;
			event.preventDefault();
			const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
			const share = (event.clientX - rect.left) / rect.width;
			const zone = share < 0.3 ? "left" : share > 0.7 ? "right" : "centre";
			if (hover.paneId !== leaf.id || hover.zone !== zone) {
				hover.paneId = leaf.id;
				hover.zone = zone;
			}
		}}
		ondragleave={() => {
			if (hover.paneId === leaf.id) {
				hover.paneId = undefined;
				hover.zone = undefined;
			}
		}}
		ondrop={(event) => {
			event.preventDefault();
			drop((hover.zone ?? "centre") as "left" | "right" | "centre");
		}}
	>
		{#if drag.tab}
			<div class="zones">
				<div
					class="zone left"
					class:over={zoneHover("left")}
					ondragover={(event) => {
						event.preventDefault();
						event.stopPropagation();
						hover.paneId = leaf.id;
						hover.zone = "left";
					}}
					ondrop={(event) => {
						event.preventDefault();
						event.stopPropagation();
						drop("left");
					}}
				>{#if zoneHover("left")}<span class="chip">Split left</span>{/if}</div>
				<div
					class="zone centre"
					class:over={zoneHover("centre")}
					ondragover={(event) => {
						event.preventDefault();
						event.stopPropagation();
						hover.paneId = leaf.id;
						hover.zone = "centre";
					}}
					ondrop={(event) => {
						event.preventDefault();
						event.stopPropagation();
						drop("centre");
					}}
				>{#if zoneHover("centre")}<span class="chip">Add tab</span>{/if}</div>
				<div
					class="zone right"
					class:over={zoneHover("right")}
					ondragover={(event) => {
						event.preventDefault();
						event.stopPropagation();
						hover.paneId = leaf.id;
						hover.zone = "right";
					}}
					ondrop={(event) => {
						event.preventDefault();
						event.stopPropagation();
						drop("right");
					}}
				>{#if zoneHover("right")}<span class="chip">Split right</span>{/if}</div>
			</div>
		{/if}
		{#snippet bar()}
			<TabBar
				tabs={leaf.tabs}
				activeTabId={leaf.activeTabId}
				focused={isActive}
				{projects}
				{cwd}
				onselect={(id) => layout.selectTab(leaf.id, id)}
				onclose={(id) => layout.closeTab(leaf.id, id)}
				onnew={(kind) => (kind === "chat" ? layout.startCreating() : layout.openWorking(kind))}
				oncwd={layout.setCwd}
				onzoom={() => layout.toggleZoom(leaf.id)}
				onclosepane={canClosePane ? () => layout.closePane(leaf.id) : undefined}
			/>
		{/snippet}
		{@render bar()}
		<div class="content">
			{#if leaf.activeTabId}
				<Pane
					tab={leaf.tabs.find((tab) => tabId(tab) === leaf.activeTabId)!}
					{layout}
					{handle}
					{cwd}
					{onopen}
					active={isActive}
				/>
			{:else}
				<div class="empty">
					<div class="glyph"><Icon name="chat-round-line" size={24} /></div>
					<h2>No chat open</h2>
					<p>Pick a task from the sidebar or start a new chat to begin.</p>
					<button type="button" class="new" onclick={() => layout.startCreating()}>
						<Icon name="compose" size={14} /> New Chat
					</button>
				</div>
			{/if}
		</div>
	</section>
{:else if node.type === "split"}
	<div class="split" class:resizing class:horizontal={node.direction === "horizontal"} class:vertical={node.direction === "vertical"}>
		<div class="side" style:flex="{node.sizes[0]} 1 0">
			<PaneTree node={node.children[0]} {layout} {projects} {handle} {chatCwd} {onopen} />
		</div>
		<div
			class="divider"
			class:horizontal={node.direction === "horizontal"}
			onpointerdown={(event) => startResize(event, node.id)}
		>
			<span class="line"></span>
		</div>
		<div class="side" style:flex="{node.sizes[1]} 1 0">
			<PaneTree node={node.children[1]} {layout} {projects} {handle} {chatCwd} {onopen} />
		</div>
	</div>
{/if}

<style>
	.leaf {
		position: relative;
		display: flex;
		flex: 1;
		flex-direction: column;
		min-width: 0;
		min-height: 0;
		overflow: hidden;
		background: var(--chat-canvas);
	}

	.leaf.dim {
		opacity: 0.92;
	}

	.content {
		display: flex;
		flex: 1;
		flex-direction: column;
		min-height: 0;
		overflow: hidden;
	}

	.zones {
		position: absolute;
		inset: 0;
		z-index: 10;
		display: flex;
		gap: 6px;
		padding: 6px;
		pointer-events: none;
	}

	.zone {
		display: flex;
		flex: 1;
		align-items: center;
		justify-content: center;
		border-radius: 8px;
		pointer-events: auto;
	}

	.zone.over {
		background: color-mix(in srgb, var(--accent) 12%, transparent);
		border: 2px solid color-mix(in srgb, var(--accent) 65%, transparent);
	}

	.chip {
		padding: 8px 12px;
		border: 1px solid var(--accent);
		border-radius: 6px;
		background: var(--surface);
		color: var(--text);
		font-size: 12px;
	}

	.empty {
		display: flex;
		flex: 1;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: 6px;
		background: var(--chat-canvas);
		padding: 24px;
		text-align: center;
	}

	.empty .glyph {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 44px;
		height: 44px;
		border: 1px solid var(--border);
		border-radius: 12px;
		color: var(--accent);
	}

	.empty h2 {
		margin: 14px 0 0;
		font-size: 20px;
		font-weight: 500;
		color: var(--text);
	}

	.empty p {
		max-width: 360px;
		margin: 0;
		font-size: 12.5px;
		line-height: 19px;
		color: var(--text-tertiary);
	}

	.empty .new {
		display: flex;
		align-items: center;
		gap: 8px;
		height: 34px;
		margin-top: 10px;
		padding: 0 16px;
		border: 1px solid var(--border);
		border-radius: 8px;
		background: var(--chat-canvas);
		color: var(--on-inverse, var(--text));
		font: inherit;
		font-size: 13px;
		font-weight: 500;
		cursor: pointer;
	}

	.empty .new:hover {
		border-color: var(--accent);
	}

	.split {
		display: flex;
		flex: 1;
		min-width: 0;
		min-height: 0;
		overflow: hidden;
	}

	.split.horizontal {
		flex-direction: row;
	}

	.split.vertical {
		flex-direction: column;
	}

	.side {
		display: flex;
		min-width: 0;
		min-height: 0;
		overflow: hidden;
	}

	.divider {
		display: flex;
		flex: none;
		align-items: center;
		justify-content: center;
		margin: -2px;
		cursor: col-resize;
		touch-action: none;
	}

	.divider.horizontal {
		width: 6px;
	}

	.divider .line {
		width: 1px;
		height: 100%;
		background: var(--border);
	}

	.divider:hover .line {
		background: color-mix(in srgb, var(--accent) 40%, transparent);
	}
</style>
