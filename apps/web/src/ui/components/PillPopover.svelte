<script lang="ts">
	import { Popover } from "bits-ui";
	import type { Snippet } from "svelte";
	import Icon from "./Icon.svelte";

	/** A pill that opens a 300px card above itself, with an icon title and a counter in its header. */
	let {
		trigger,
		icon,
		title,
		counter,
		children,
		open = $bindable(false),
	}: {
		trigger: Snippet;
		icon: string;
		title: string;
		counter: string;
		children: Snippet;
		open?: boolean;
	} = $props();
</script>

<Popover.Root bind:open>
	<Popover.Trigger class="pill-trigger">{@render trigger()}</Popover.Trigger>
	<Popover.Portal>
		<Popover.Content class="pill-card" side="top" align="start" sideOffset={6} collisionPadding={8}>
			<div class="head">
				<span class="title"><Icon name={icon} size={12} />{title}</span>
				<span class="counter">{counter}</span>
			</div>
			<div class="rows">{@render children()}</div>
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>

<style>
	:global(.pill-trigger) {
		display: inline-flex;
		padding: 0;
		border: 0;
		background: transparent;
	}

	:global(.pill-card) {
		z-index: 50;
		display: flex;
		width: 300px;
		max-height: 340px;
		flex-direction: column;
		border: 1px solid var(--border-strong);
		border-radius: 12px;
		background: var(--raised);
		box-shadow: 0 20px 40px rgba(0, 0, 0, 0.5);
		overflow: hidden;
		outline: 0;
	}

	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: 8px 11px;
		border-bottom: 1px solid var(--border);
		font-size: 10.5px;
	}

	.title {
		display: flex;
		align-items: center;
		gap: 6px;
		font-weight: 700;
		color: var(--text-secondary);
	}

	.counter {
		font-weight: 500;
		color: var(--text-tertiary);
	}

	.rows {
		display: flex;
		max-height: 300px;
		flex-direction: column;
		gap: 1px;
		padding: 5px;
		overflow-y: auto;
	}
</style>
