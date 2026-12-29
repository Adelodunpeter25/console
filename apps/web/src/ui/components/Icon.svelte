<script lang="ts" module>
	import "./icons.css";

	// A copy of the desktop's icons; `bun run icons` refreshes it, and dev and build do that first.
	const files = import.meta.glob<string>("../../assets/icons/*.svg", {
		query: "?url",
		import: "default",
		eager: true,
	});

	const urls = new Map(
		Object.entries(files).map(([path, url]) => [path.slice(path.lastIndexOf("/") + 1, -4), url]),
	);
</script>

<script lang="ts">
	/** An icon by its file name on the desktop, without `.svg`: `chevron-down`, `trash-bin-minimalistic`. */
	let { name, size = 16 }: { name: string; size?: number } = $props();

	const url = $derived(urls.get(name));

	$effect(() => {
		if (!url) console.warn(`No icon named "${name}" in the desktop icon folder`);
	});
</script>

{#if url}
	<span class="ui-icon" style:--icon={`url("${url}")`} style:--size="{size}px" aria-hidden="true"></span>
{/if}
