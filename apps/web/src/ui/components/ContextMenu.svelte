<script lang="ts" module>
	import type { Component } from "svelte";

	export type MenuItem = {
		label: string;
		icon?: string;
		/** Shown beside the label, e.g. `Mod+C`. */
		shortcut?: string;
		danger?: boolean;
		disabled?: boolean;
		onselect: () => void;
		/** Makes the row open a submenu; `onselect` is then not used. */
		sub?: MenuItem[];
	};
	export type MenuEntry = MenuItem | "separator";
</script>

<script lang="ts">
	import Icon from "./Icon.svelte";
	import { ContextMenu } from "bits-ui";
	import type { Snippet } from "svelte";
	import Kbd from "./Kbd.svelte";

	/** `items` may be a function: it runs each time the menu opens, so it can read the selection then. */
	let {
		items,
		children,
	}: { items: MenuEntry[] | (() => MenuEntry[]); children: Snippet } = $props();

	let entries = $state.raw<MenuEntry[]>([]);

	function opened(open: boolean) {
		if (open) entries = typeof items === "function" ? items() : items;
	}
</script>

<ContextMenu.Root onOpenChange={opened}>
	<ContextMenu.Trigger class="trigger">{@render children()}</ContextMenu.Trigger>
	<ContextMenu.Portal>
		<ContextMenu.Content class="menu" collisionPadding={8} onCloseAutoFocus={(event) => event.preventDefault()}>
			{#each entries as entry, index (index)}
				{#if entry === "separator"}
					<ContextMenu.Separator class="separator" />
				{:else if entry.sub}
					<ContextMenu.Sub>
						<ContextMenu.SubTrigger class="item">
							<span class="glyph">{#if entry.icon}<Icon name={entry.icon} size={14} />{/if}</span>
							<span class="label">{entry.label}</span>
							<Icon name="chevron-right" size={12} />
						</ContextMenu.SubTrigger>
						<ContextMenu.Portal>
							<ContextMenu.SubContent class="menu" collisionPadding={8} sideOffset={4}>
								{#each entry.sub as item (item.label)}
									<ContextMenu.Item class="item" onSelect={item.onselect}>
										<span class="glyph">{#if item.icon}<Icon name={item.icon} size={14} />{/if}</span>
										<span class="label">{item.label}</span>
									</ContextMenu.Item>
								{/each}
							</ContextMenu.SubContent>
						</ContextMenu.Portal>
					</ContextMenu.Sub>
				{:else}
					<ContextMenu.Item
						class={["item", entry.danger && "danger"]}
						disabled={entry.disabled}
						onSelect={entry.onselect}
					>
						<span class="glyph">
							{#if entry.icon}<Icon name={entry.icon} size={14} />{/if}
						</span>
						<span class="label">{entry.label}</span>
						{#if entry.shortcut}<Kbd keys={entry.shortcut} />{/if}
					</ContextMenu.Item>
				{/if}
			{/each}
		</ContextMenu.Content>
	</ContextMenu.Portal>
</ContextMenu.Root>

<style>
	:global(.trigger) {
		display: contents;
	}

	:global(.menu) {
		z-index: 50;
		min-width: 200px;
		padding: 5px;
		border: 1px solid var(--border-strong);
		border-radius: 10px;
		background: var(--raised);
		box-shadow: 0 12px 32px rgba(0, 0, 0, 0.5);
		outline: 0;
	}

	:global(.menu .item) {
		display: flex;
		align-items: center;
		gap: 8px;
		height: 30px;
		padding: 0 8px;
		border-radius: 6px;
		font-size: 12.5px;
		color: var(--text);
		cursor: default;
		outline: 0;
		user-select: none;
	}

	:global(.menu .item[data-highlighted]),
	:global(.menu .item[data-state="open"]) {
		background: var(--hover);
	}

	:global(.menu .item[data-disabled]) {
		opacity: 0.4;
	}

	:global(.menu .item.danger) {
		color: var(--danger);
	}

	:global(.menu .glyph) {
		display: flex;
		width: 14px;
		color: var(--text-tertiary);
	}

	:global(.menu .label) {
		flex: 1;
	}

	:global(.menu .separator) {
		height: 1px;
		margin: 4px 2px;
		background: var(--border);
	}
</style>
