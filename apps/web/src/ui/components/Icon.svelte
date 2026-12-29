<script lang="ts" module>
	import "./icons.css";

	// The desktop's own icon folder, so an icon added or changed there shows here too.
	const files = import.meta.glob<string>("../../../../desktop/assets/icons/*.svg", {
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
