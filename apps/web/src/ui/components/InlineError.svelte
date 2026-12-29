<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { Snippet } from "svelte";

	let { children }: { children: Snippet } = $props();
</script>

<p class="error" role="alert">
	<Icon name="alert" size={14} />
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
