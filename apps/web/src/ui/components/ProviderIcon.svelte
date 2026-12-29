<script lang="ts">
	import Icon from "./Icon.svelte";
	import { providerIconUrl } from "../utils/provider-icons.ts";

	let { provider, size = 14 }: { provider: string; size?: number } = $props();

	const url = $derived(providerIconUrl(provider));
</script>

{#if url}
	<span class="logo" style="width: {size}px; height: {size}px; --logo: url('{url}')"></span>
{:else}
	<Icon name="sparkle" {size} />
{/if}

<style>
	.logo {
		display: inline-block;
		flex: none;
		background: currentColor;
		mask: var(--logo) center / contain no-repeat;
		-webkit-mask: var(--logo) center / contain no-repeat;
	}
</style>
