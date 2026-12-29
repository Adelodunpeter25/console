<script lang="ts">
	import type { Snippet } from "svelte";
	import type { HTMLInputAttributes } from "svelte/elements";

	let {
		label,
		value = $bindable(""),
		trailing,
		...rest
	}: { label: string; value?: string; trailing?: Snippet } & Omit<HTMLInputAttributes, "value"> =
		$props();

	const id = $props.id();
</script>

<div class="field">
	<label class="label" for={id}>{label}</label>
	<div class="box">
		<input {id} bind:value {...rest} />
		{@render trailing?.()}
	</div>
</div>

<style>
	.field {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}

	.label {
		font-size: 11.5px;
		font-weight: 500;
		color: var(--text-secondary);
	}

	.box {
		display: flex;
		align-items: center;
		gap: 6px;
		padding: 9px 10px;
		border: 1px solid var(--border-strong);
		border-radius: 8px;
		background: var(--canvas);
	}

	.box:focus-within {
		border-color: var(--accent);
	}

	input {
		flex: 1;
		min-width: 0;
		padding: 0;
		border: 0;
		outline: 0;
		background: transparent;
		font-size: 14px;
		line-height: 20px;
	}

	input::placeholder {
		color: var(--text-ghost);
	}
</style>
