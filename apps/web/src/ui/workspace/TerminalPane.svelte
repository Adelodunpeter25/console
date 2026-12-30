<script lang="ts">
	import type { TerminalShell, TerminalShells } from "$lib/index.ts";
	import IconButton from "../components/IconButton.svelte";
	import { useReadable } from "../utils/use-readable.svelte.ts";

	let { shells, cwd }: { shells: TerminalShells; cwd: string } = $props();

	let screen = $state<HTMLDivElement>();
	/** A shell swapped in after a restart takes precedence over the per-project one. */
	let replaced = $state<TerminalShell>();
	const shell = $derived(replaced ?? shells.get(cwd));
	const status = useReadable(() => shell.status);

	// A new shell after a restart goes into the same screen.
	$effect(() => {
		if (screen) shell.mount(screen);
	});

	$effect(() => {
		if (screen) shell.fit();
	});

	function restart() {
		shells.close(cwd);
		replaced = shells.get(cwd);
	}
</script>

<div class="terminal">
	<div class="bar">
		<span class="path" title={shell.cwd}>{shell.cwd}</span>
		<span class={{ status: true, bad: status.current?.state === "error", busy: status.current?.state === "opening" }}>
			{#if status.current?.state === "opening"}Starting…{:else if status.current?.state === "error"}{status.current.message ?? "Connection lost."}{:else if status.current?.state === "exited"}Shell exited{/if}
		</span>
		<IconButton icon="restart" label="Close the shell and start a new one" onclick={restart} />
	</div>
	<div class="screen" bind:this={screen}></div>
</div>

<style>
	.terminal {
		display: flex;
		flex: 1;
		flex-direction: column;
		min-height: 0;
		background: var(--chat-canvas);
	}

	.bar {
		display: flex;
		flex: none;
		align-items: center;
		gap: 10px;
		padding: 6px 12px;
		border-bottom: 1px solid var(--border);
		font-size: 11.5px;
		color: var(--text-tertiary);
	}

	.path {
		flex: 1;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		direction: rtl;
		text-align: left;
	}

	.status {
		flex: none;
	}

	.status.busy {
		color: var(--warning);
	}

	.status.bad {
		color: var(--danger);
	}

	.screen {
		flex: 1;
		min-height: 0;
		padding: 6px 10px;
	}

	.screen :global(.xterm) {
		height: 100%;
	}
</style>
