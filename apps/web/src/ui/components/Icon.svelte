<script lang="ts" module>
	import "./icons.css";

	import { iconUrl } from "../utils/icon-urls.ts";
</script>

<script lang="ts">
	/** An icon by its file name on the desktop, without `.svg`: `chevron-down`, `trash-bin-minimalistic`. */
	let { name, size = 16 }: { name: string; size?: number } = $props();

	const url = $derived(iconUrl(name));

	$effect(() => {
		if (!url) console.warn(`No icon named "${name}" in the desktop icon folder`);
	});
</script>

{#if url}
	<span class="ui-icon" style:--icon={`url("${url}")`} style:--size="{size}px" aria-hidden="true"></span>
{/if}
