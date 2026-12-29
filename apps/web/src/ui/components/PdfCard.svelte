<script lang="ts">
	import Icon from "./Icon.svelte";
	import { useChat } from "../utils/chat-context.ts";
	import { useMediaUrl } from "../utils/media-source.svelte.ts";
	import { baseName } from "$lib/shared/path.ts";
	import FileIcon from "./FileIcon.svelte";

	let { path, label, pages }: { path: string; label?: string; pages?: number } = $props();

	let page = $state(1);

	const chat = useChat();
	const source = useMediaUrl(
		() => chat?.client,
		() => path,
		() => "pdf-page",
		() => page,
	);
</script>

<figure class="card">
	<figcaption>
		<FileIcon path="a.pdf" size={14} />
		<span class="name">{label ?? baseName(path)}</span>
		{#if pages && pages > 1}
			<span class="pager">
				<button type="button" aria-label="Previous page" disabled={page <= 1} onclick={() => (page -= 1)}>
					<Icon name="chevron-left" size={14} />
				</button>
				<span>{page} / {pages}</span>
				<button type="button" aria-label="Next page" disabled={page >= pages} onclick={() => (page += 1)}>
					<Icon name="chevron-right" size={14} />
				</button>
			</span>
		{/if}
	</figcaption>
	{#if source.failed}
		<p class="note">The page could not be drawn.</p>
	{:else if source.url}
		<img src={source.url} alt="Page {page} of {label ?? baseName(path)}" />
	{:else}
		<span class="placeholder" aria-hidden="true"></span>
	{/if}
</figure>

<style>
	.card {
		width: min(520px, 100%);
		margin: 0 auto;
		border: 1px solid var(--border);
		border-radius: 10px;
		background: var(--inset);
		overflow: hidden;
	}

	figcaption {
		display: flex;
		align-items: center;
		gap: 8px;
		height: 34px;
		padding: 0 10px;
		border-bottom: 1px solid var(--border);
		font-size: 12px;
		color: var(--text-secondary);
	}

	.name {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.pager {
		display: flex;
		align-items: center;
		gap: 4px;
		color: var(--text-tertiary);
	}

	.pager button {
		display: flex;
		padding: 3px;
		border: 0;
		border-radius: 5px;
		background: transparent;
		color: inherit;
		cursor: pointer;
	}

	.pager button:hover:not(:disabled) {
		background: var(--hover);
	}

	.pager button:disabled {
		opacity: 0.35;
		cursor: default;
	}

	img {
		display: block;
		width: 100%;
		background: #fff;
	}

	.note {
		margin: 0;
		padding: 14px;
		font-size: 12px;
		color: var(--text-tertiary);
	}

	.placeholder {
		display: block;
		height: 280px;
		background: var(--raised);
	}
</style>
