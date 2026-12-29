<script lang="ts">
	import Icon from "./Icon.svelte";
	import { copyText } from "../utils/clipboard.ts";

	let { text }: { text: string } = $props();

	let copied = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;

	async function copy() {
		copied = await copyText(text);
		clearTimeout(timer);
		timer = setTimeout(() => (copied = false), 1500);
	}
</script>

<button type="button" class="copy" aria-label={copied ? "Copied!" : "Copy"} title={copied ? "Copied!" : "Copy"} onclick={copy}>
	{#if copied}<Icon name="check" size={14} />{:else}<Icon name="copy" size={14} />{/if}
</button>

<style>
	.copy {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 27px;
		height: 27px;
		padding: 0;
		border: 0;
		border-radius: 8px;
		background: transparent;
		color: var(--text-ghost);
		cursor: default;
	}

	.copy:hover {
		background: var(--overlay-strong);
	}
</style>
