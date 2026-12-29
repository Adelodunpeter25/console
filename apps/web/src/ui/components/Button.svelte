<script lang="ts">
	import type { Snippet } from "svelte";
	import type { HTMLButtonAttributes } from "svelte/elements";

	let {
		busy = false,
		children,
		...rest
	}: { busy?: boolean; children: Snippet } & HTMLButtonAttributes = $props();
</script>

<button class={["button", busy && "busy"]} disabled={busy} {...rest}>
	{@render children()}
</button>

<style>
	.button {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 8px;
		padding: 11px;
		border: 0;
		border-radius: 8px;
		background: var(--accent);
		color: var(--on-accent);
		font-size: 14px;
		font-weight: 600;
		cursor: pointer;
	}

	.button:hover:not(:disabled) {
		opacity: 0.9;
	}

	.busy {
		opacity: 0.6;
		cursor: default;
	}
</style>
