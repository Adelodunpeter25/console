<script lang="ts">
	import Icon from "./Icon.svelte";
	import { copyText } from "../utils/clipboard.ts";

	/**
	 * The strip above the composer for a problem, as the desktop draws it: selectable text, a copy button
	 * that also dismisses it, and optional labeled actions such as Retry.
	 */
	let {
		message,
		actions = [],
		ondismiss,
	}: { message: string; actions?: { label: string; onclick: () => void }[]; ondismiss?: () => void } = $props();

	let copied = $state(false);

	async function copy() {
		copied = await copyText(message);
		if (copied) setTimeout(() => ondismiss?.(), 400);
	}
</script>

<div class="banner" role="alert">
	<p class="text">{message}</p>
	<button type="button" class="copy" aria-label={copied ? "Copied!" : "Copy"} title={copied ? "Copied!" : "Copy"} onclick={copy}>
		{#if copied}<Icon name="check" size={13} />{:else}<Icon name="copy" size={13} />{/if}
	</button>
	{#each actions as action (action.label)}
		<button type="button" class="action" onclick={action.onclick}>{action.label}</button>
	{/each}
</div>

<style>
	.banner {
		display: flex;
		align-items: center;
		gap: 6px;
		padding: 7px 10px;
		border: 1px solid rgba(226, 114, 106, 0.35);
		border-radius: 6px;
		background: var(--composer);
	}

	.text {
		flex: 1;
		min-width: 0;
		margin: 0;
		font-size: 11.5px;
		color: var(--danger);
		user-select: text;
		-webkit-user-select: text;
		overflow-wrap: anywhere;
	}

	.copy {
		display: flex;
		flex: none;
		align-items: center;
		justify-content: center;
		width: 22px;
		height: 22px;
		padding: 0;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--text-tertiary);
		cursor: default;
	}

	.copy:hover {
		background: var(--overlay-strong);
	}

	.action {
		flex: none;
		padding: 2px 6px;
		border: 0;
		border-radius: 4px;
		background: var(--danger-soft);
		font-size: 11px;
		color: var(--text);
		cursor: pointer;
	}

	.action:hover {
		background: rgba(226, 114, 106, 0.32);
	}
</style>
