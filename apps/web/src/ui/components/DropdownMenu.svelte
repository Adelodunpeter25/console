<script lang="ts">
	import Icon from "./Icon.svelte";
	import { DropdownMenu } from "bits-ui";
	import type { Snippet } from "svelte";

	export type Choice = { value: string; label: string; hint?: string; icon?: Snippet };

	let {
		choices,
		selected,
		onchoose,
		trigger,
		heading,
		side = "top",
	}: {
		choices: readonly Choice[];
		selected?: string;
		onchoose: (value: string) => void;
		trigger: Snippet<[{ open: boolean }]>;
		heading?: string;
		side?: "top" | "bottom";
	} = $props();

	let open = $state(false);
</script>

<DropdownMenu.Root bind:open>
	<DropdownMenu.Trigger class="menu-trigger">{@render trigger({ open })}</DropdownMenu.Trigger>
	<DropdownMenu.Portal>
		<DropdownMenu.Content class="menu dropdown" {side} align="start" sideOffset={6} collisionPadding={8}>
			{#if heading}<div class="heading">{heading}</div>{/if}
			<div class="scroll">
				{#each choices as choice (choice.value)}
					<DropdownMenu.Item class="item" onSelect={() => onchoose(choice.value)}>
						<span class="glyph">{@render choice.icon?.()}</span>
						<span class="label">{choice.label}</span>
						{#if choice.hint}<span class="hint">{choice.hint}</span>{/if}
						<span class="tick">{#if choice.value === selected}<Icon name="check" size={13} />{/if}</span>
					</DropdownMenu.Item>
				{/each}
			</div>
		</DropdownMenu.Content>
	</DropdownMenu.Portal>
</DropdownMenu.Root>

<style>
	:global(.menu-trigger) {
		display: inline-flex;
		padding: 0;
		border: 0;
		background: transparent;
	}

	:global(.dropdown) {
		min-width: 220px;
	}

	.heading {
		padding: 6px 8px 4px;
		font-size: 11px;
		color: var(--text-tertiary);
	}

	.scroll {
		max-height: 320px;
		overflow-y: auto;
	}

	.hint {
		font-size: 11px;
		color: var(--text-ghost);
	}

	.tick {
		display: flex;
		width: 14px;
		color: var(--accent);
	}
</style>
