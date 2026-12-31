<script lang="ts">
	let { keys }: { keys: string } = $props();

	const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
	const SYMBOLS: Record<string, string> = isMac
		? { Mod: "⌘", Shift: "⇧", Alt: "⌥", Enter: "↵" }
		: { Mod: "Ctrl", Shift: "Shift", Alt: "Alt", Enter: "↵" };

	const parts = $derived(keys.split("+").map((key) => SYMBOLS[key] ?? key.toUpperCase()));
</script>

<span class="kbd">{parts.join(isMac ? "" : "+")}</span>

<style>
	.kbd {
		font-family: "Segoe UI Symbol", system-ui, sans-serif;
		font-size: 11px;
		color: var(--text-ghost);
		white-space: nowrap;
	}
</style>
