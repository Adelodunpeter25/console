<script lang="ts">
	import { Brain } from "@lucide/svelte";
	import Disclosure from "./Disclosure.svelte";
	import Markdown from "./Markdown.svelte";

	let { text, streaming = false }: { text: string; streaming?: boolean } = $props();

	let open = $state(false);
</script>

<Disclosure bind:open>
	{#snippet header()}
		<Brain size={14} />
		<span class="label">{streaming ? "Thinking…" : "Thought"}</span>
	{/snippet}
	<div class="text"><Markdown {text} {streaming} /></div>
</Disclosure>

<style>
	.label {
		font-weight: 500;
	}

	.text {
		margin-left: 8px;
		padding-left: 10px;
		border-left: 2px solid var(--border);
		font-style: italic;
		opacity: 0.8;
	}
</style>
