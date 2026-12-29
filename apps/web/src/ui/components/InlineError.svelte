<script lang="ts">
	import { CircleAlert } from "@lucide/svelte";
	import type { Snippet } from "svelte";

	let { children }: { children: Snippet } = $props();
</script>

<p class="error" role="alert">
	<CircleAlert size={14} />
	{@render children()}
</p>

<style>
	.error {
		display: flex;
		align-items: center;
		gap: 6px;
		margin: 0;
		font-size: 12.5px;
		color: var(--danger);
	}
</style>
