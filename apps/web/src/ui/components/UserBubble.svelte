<script lang="ts">
	import type { UserMessage } from "$lib/index.ts";
	import { splitMentions } from "../utils/mentions.ts";

	let { message }: { message: UserMessage } = $props();

	const segments = $derived(splitMentions(message.displayText, message.mentions));
</script>

<div class="row">
	<div class="bubble">
		{#each segments as segment, index (index)}
			{#if segment.type === "chip"}
				<span class="chip">{segment.label}</span>
			{:else}{segment.text}{/if}
		{/each}
	</div>
</div>

<style>
	.row {
		display: flex;
		justify-content: flex-end;
	}

	.bubble {
		max-width: 540px;
		padding: 10px 14px;
		border: 1px solid var(--user-bubble-border);
		border-radius: 12px;
		background: var(--user-bubble);
		font-size: 14px;
		line-height: 1.6;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}

	.chip {
		padding: 1px 6px;
		border-radius: 5px;
		background: var(--code-wash);
		font-size: 13px;
		font-weight: 500;
	}
</style>
