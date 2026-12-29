<script lang="ts">
	import Icon from "./Icon.svelte";
	import Disclosure from "./Disclosure.svelte";
	import Markdown from "./Markdown.svelte";

	let { text, streaming = false }: { text: string; streaming?: boolean } = $props();

	let open = $state(false);

	// What the folded row shows after the label: the start of the thought, on one line.
	const preview = $derived(text.trim().split(/\s+/).join(" ").slice(0, 160));
</script>

<Disclosure bind:open glyphSize={12}>
	{#snippet glyph()}<span class="brain"><Icon name="brain" size={12} /></span>{/snippet}
	{#snippet header()}
		<span class="label">{streaming ? "Thinking" : "Thought"}</span>
		{#if !open && preview}<span class="preview">{preview}</span>{/if}
	{/snippet}
	<div class="text"><Markdown {text} {streaming} /></div>
</Disclosure>

<style>
	.brain {
		display: flex;
		color: var(--accent);
	}

	.label {
		flex: none;
		font-size: 12px;
		font-weight: 500;
		color: var(--text-secondary);
	}

	.preview {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 12px;
		color: var(--text-ghost);
	}

	.text {
		padding: 4px 0 0 18px;
		color: var(--text-secondary);
	}
</style>
