<script lang="ts">
	import Icon from "./Icon.svelte";
	import { mentionKind } from "$lib/shared/composer/mentions.ts";
	import FileIcon from "./FileIcon.svelte";
	import ProviderIcon from "./ProviderIcon.svelte";
	import { providerColor } from "../utils/provider-icons.ts";

	/** What a chip shows before its label: its kind, or an X while the pointer is on it, or its upload state. */
	let {
		path,
		size = 14,
		hovered = false,
		status,
	}: { path: string; size?: number; hovered?: boolean; status?: "uploading" | "failed" } = $props();

	const kind = $derived(mentionKind(path));
	const provider = $derived(kind === "model" ? path.slice(6).split(":")[0] : "");
</script>

<span class="icon" style:width="{size}px" style:height="{size}px">
	{#if hovered}<span class="text"><Icon name="x" {size} /></span>
	{:else if status === "uploading"}<span class="spin"><Icon name="loader-circle" {size} /></span>
	{:else if status === "failed"}<span class="failed"><Icon name="triangle-alert" {size} /></span>
	{:else if kind === "skill"}<span class="accent"><Icon name="sparkle" {size} /></span>
	{:else if kind === "chat"}<span class="accent"><Icon name="chat-round-line" {size} /></span>
	{:else if kind === "image"}<FileIcon path="image.png" {size} />
	{:else if kind === "model"}<span style:color={providerColor(provider) ?? "var(--text)"}><ProviderIcon {provider} {size} /></span>
	{:else if path.endsWith("/")}<span class="accent"><Icon name="folder" {size} /></span>
	{:else}<FileIcon {path} {size} />{/if}
</span>

<style>
	.icon {
		display: inline-flex;
		align-items: center;
		justify-content: center;
	}

	.icon > span {
		display: flex;
	}

	.accent {
		color: var(--accent);
	}

	.text {
		color: var(--text);
	}

	.failed {
		color: var(--danger);
	}

	.spin {
		color: var(--text-secondary);
		animation: turn 1s linear infinite;
	}

	@keyframes turn {
		to {
			transform: rotate(360deg);
		}
	}
</style>
