<script lang="ts">
	import { fileIconUrl } from "../utils/file-icons.ts";

	let { path, iconKey, size = 14 }: { path?: string; iconKey?: string; size?: number } = $props();

	const src = $derived(iconKey ? fileIconUrl(iconKey, true) : fileIconUrl(path ?? ""));
</script>

<img class="icon" {src} alt="" width={size} height={size} draggable="false" />

<style>
	.icon {
		flex: none;
		display: block;
	}
</style>
