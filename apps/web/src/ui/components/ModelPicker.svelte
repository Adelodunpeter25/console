<script lang="ts">
	import Icon from "./Icon.svelte";
	import { Popover } from "bits-ui";
	import type { Catalog, SelectedModel } from "$lib/index.ts";
	import { formatContextWindow, formatModelName } from "$lib/shared/format.ts";
	import { useReadable } from "../utils/use-readable.svelte.ts";
	import MenuChip from "./MenuChip.svelte";
	import ProviderIcon from "./ProviderIcon.svelte";

	let {
		catalog,
		selected,
		onchoose,
	}: { catalog: Catalog; selected?: SelectedModel; onchoose: (model: SelectedModel) => void } = $props();

	const providers = useReadable(() => catalog.providers);
	const favorites = useReadable(() => catalog.favorites);

	let open = $state(false);
	let tab = $state<string>("favorites");
	let query = $state("");
	let highlight = $state<number>();
	let search = $state<HTMLInputElement>();

	const list = $derived(providers.current ?? []);
	const isSelected = (provider: string, modelId: string) => selected?.provider === provider && selected?.modelId === modelId;
	const isFavorite = (provider: string, modelId: string) =>
		(favorites.current ?? []).some((f) => f.provider === provider && f.modelId === modelId);

	// The tab may name a provider that is gone, or none was chosen yet: fall back to the first one.
	const activeTab = $derived(tab === "favorites" || list.some((p) => p.name === tab) ? tab : (list[0]?.name ?? "favorites"));

	const rows = $derived.by(() => {
		const wanted = query.trim().toLowerCase();
		const all = list.flatMap((provider) =>
			provider.models.map((model) => ({ provider, model })),
		);
		const pool =
			activeTab === "favorites"
				? all.filter(({ provider, model }) => isFavorite(provider.name, model.id))
				: all
						.filter(({ provider }) => provider.name === activeTab)
						// Starred models first; the sort is stable, so each group keeps the catalog's order.
						.sort((a, b) => Number(isFavorite(b.provider.name, b.model.id)) - Number(isFavorite(a.provider.name, a.model.id)));
		return wanted ? pool.filter(({ model }) => model.id.toLowerCase().includes(wanted)) : pool;
	});
	const current = $derived(
		highlight !== undefined
			? Math.min(highlight, rows.length - 1)
			: Math.max(0, rows.findIndex(({ provider, model }) => isSelected(provider.name, model.id))),
	);

	function choose(provider: string, modelId: string) {
		onchoose({ provider, modelId });
		open = false;
	}

	function move(by: number) {
		if (!rows.length) return;
		highlight = (current + by + rows.length) % rows.length;
		queueMicrotask(() => document.querySelector(`[data-model-row="${highlight}"]`)?.scrollIntoView({ block: "nearest" }));
	}

	function cycle(by: number) {
		const names = ["favorites", ...list.map((p) => p.name)];
		tab = names[(names.indexOf(activeTab) + by + names.length) % names.length];
		highlight = undefined;
	}

	function key(event: KeyboardEvent) {
		if (event.key === "ArrowDown") (event.preventDefault(), move(1));
		else if (event.key === "ArrowUp") (event.preventDefault(), move(-1));
		else if (event.key === "Tab") (event.preventDefault(), cycle(event.shiftKey ? -1 : 1));
		else if (event.key === "Enter") {
			event.preventDefault();
			const row = rows[current];
			if (row) choose(row.provider.name, row.model.id);
		}
	}

	$effect(() => {
		if (open) {
			query = "";
			highlight = undefined;
			queueMicrotask(() => search?.focus());
		}
	});
</script>

<Popover.Root bind:open>
	<Popover.Trigger class="picker-trigger">
		<MenuChip label={selected ? formatModelName(selected.modelId) : "Select Model"} selected={open}>
			{#snippet icon()}<ProviderIcon provider={selected?.provider ?? ""} size={11} />{/snippet}
		</MenuChip>
	</Popover.Trigger>
	<Popover.Portal>
		<Popover.Content class="picker" side="top" align="start" sideOffset={6} collisionPadding={8} onOpenAutoFocus={(e) => e.preventDefault()}>
			<div class="rail">
				<button type="button" class={["tab", activeTab === "favorites" && "on"]} aria-label="Favorites" onclick={() => ((tab = "favorites"), (highlight = undefined))}>
					<Icon name="star" size={16} />
				</button>
				<span class="divider"></span>
				{#each list as provider (provider.name)}
					<button type="button" class={["tab", activeTab === provider.name && "on"]} aria-label={provider.displayName} title={provider.displayName} onclick={() => ((tab = provider.name), (highlight = undefined))}>
						<ProviderIcon provider={provider.name} size={17} />
					</button>
				{/each}
			</div>
			<div class="main">
				<div class="search">
					<Icon name="search" size={13} />
					<input bind:this={search} bind:value={query} placeholder="Search models" aria-label="Search models" onkeydown={key} oninput={() => (highlight = undefined)} />
				</div>
				<div class="rows" role="listbox">
					{#each rows as { provider, model }, index (provider.name + model.id)}
						<div role="option" aria-selected={isSelected(provider.name, model.id)} tabindex="-1" data-model-row={index} class={["row", (isSelected(provider.name, model.id) || index === current) && "lit"]} onclick={() => choose(provider.name, model.id)} onkeydown={() => {}}>
							<span class="text">
								<span class="name">{formatModelName(model.id)}</span>
								<span class="sub">
									<ProviderIcon provider={provider.name} size={10.5} />
									{provider.displayName} · {formatContextWindow(model.contextWindow)} context
								</span>
							</span>
							<button type="button" class={["star", isFavorite(provider.name, model.id) && "fav"]} aria-label="Favorite" onclick={(e) => { e.stopPropagation(); void catalog.setFavorite({ provider: provider.name, modelId: model.id }, !isFavorite(provider.name, model.id)); }}>
								<Icon name={isFavorite(provider.name, model.id) ? "star-filled" : "star"} size={13} />
							</button>
						</div>
					{:else}
						<p class="empty">{list.length === 0 ? "Connect a provider in Settings" : activeTab === "favorites" && !query ? "No Favourites" : "No models found"}</p>
					{/each}
				</div>
			</div>
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>

<style>
	:global(.picker-trigger) {
		display: inline-flex;
		padding: 0;
		border: 0;
		background: transparent;
	}

	:global(.picker) {
		z-index: 50;
		display: flex;
		width: 400px;
		max-width: calc(100vw - 16px);
		height: 350px;
		border: 1px solid var(--border);
		border-radius: 13px;
		background: var(--canvas);
		box-shadow: 0 20px 40px rgba(0, 0, 0, 0.5);
		overflow: hidden;
		outline: 0;
	}

	.rail {
		display: flex;
		flex: none;
		width: 50px;
		flex-direction: column;
		align-items: center;
		gap: 4px;
		padding: 5px;
		border-right: 1px solid var(--border);
		background: var(--canvas);
	}

	.tab {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 38px;
		height: 38px;
		padding: 0;
		border: 0;
		border-radius: 7px;
		background: transparent;
		color: var(--text-secondary);
		cursor: default;
	}

	.tab:hover {
		background: var(--hover);
	}

	.on {
		background: var(--overlay-strong);
		color: var(--text);
	}

	.divider {
		width: 34px;
		height: 1px;
		margin: 3px 0;
		background: var(--border);
	}

	.main {
		display: flex;
		flex: 1;
		min-width: 0;
		flex-direction: column;
	}

	.search {
		display: flex;
		align-items: center;
		gap: 6px;
		flex: none;
		height: 30px;
		margin: 8px 8px 0;
		padding: 0 8px;
		border: 1px solid var(--border-strong);
		border-radius: 7px;
		background: var(--inset);
		color: var(--text-ghost);
	}

	.search input {
		flex: 1;
		min-width: 0;
		border: 0;
		outline: 0;
		background: transparent;
		font-size: 12.5px;
		color: var(--text);
	}

	.rows {
		display: flex;
		flex: 1;
		flex-direction: column;
		gap: 3px;
		padding: 8px;
		overflow-y: auto;
	}

	.row {
		display: flex;
		flex: none;
		align-items: center;
		justify-content: space-between;
		height: 54px;
		padding: 0 12px;
		border-radius: 8px;
		cursor: default;
	}

	.row:hover {
		background: var(--hover);
	}

	.lit,
	.lit:hover {
		background: var(--overlay-strong);
	}

	.text {
		display: flex;
		min-width: 0;
		flex: 1;
		flex-direction: column;
		gap: 3px;
	}

	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 13px;
		font-weight: 600;
		color: var(--text);
	}

	.sub {
		display: flex;
		align-items: center;
		gap: 5px;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 11px;
		color: var(--text-tertiary);
	}

	.star {
		display: flex;
		padding: 4px;
		border: 0;
		border-radius: 4px;
		background: transparent;
		color: var(--text-ghost);
		cursor: default;
	}

	.star:hover {
		background: var(--raised);
	}

	.fav {
		color: #b8784f;
	}

	.empty {
		margin: auto;
		font-size: 11.5px;
		color: var(--text-tertiary);
	}
</style>
