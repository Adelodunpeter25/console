<script lang="ts">
	let { code, maxHeight = 240 }: { code: string; maxHeight?: number } = $props();
</script>

<pre class="block" style:max-height="{maxHeight}px"><code>{code}</code></pre>

<style>
	.block {
		margin: 0;
		overflow: auto;
		padding: 10px 12px;
		border: 1px solid var(--border);
		border-radius: 8px;
		background: var(--inset);
		color: var(--text-secondary);
		font-family: var(--font-mono);
		font-size: 12px;
		line-height: 1.6;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
</style>
