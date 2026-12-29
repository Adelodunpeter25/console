<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { HTMLInputAttributes } from "svelte/elements";
	import TextField from "./TextField.svelte";

	let {
		label,
		value = $bindable(""),
		...rest
	}: { label: string; value?: string } & Omit<HTMLInputAttributes, "value" | "type"> = $props();

	let visible = $state(false);
</script>

<TextField {label} bind:value type={visible ? "text" : "password"} {...rest}>
	{#snippet trailing()}
		<button
			type="button"
			class="eye"
			aria-label={visible ? "Hide password" : "Show password"}
			onclick={() => (visible = !visible)}
		>
			{#if visible}<Icon name="eye-off" size={16} />{:else}<Icon name="eye" size={16} />{/if}
		</button>
	{/snippet}
</TextField>

<style>
	.eye {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: 26px;
		height: 26px;
		padding: 0;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--text-secondary);
		cursor: pointer;
	}

	.eye:hover {
		background: rgba(225, 228, 232, 0.05);
	}
</style>
