<script lang="ts">
	import { formatWorkingElapsed } from "$lib/shared/time.ts";
	import { useNow } from "../utils/use-now.svelte.ts";

	let { startedAt }: { startedAt: number } = $props();

	const now = useNow(() => true);
	const seconds = $derived(Math.max(0, (now.current - startedAt) / 1000));
</script>

<div class="working" role="status">
	<span class="dots" aria-hidden="true"><i></i><i></i><i></i></span>
	<span>Working for {formatWorkingElapsed(seconds)}</span>
</div>

<style>
	.working {
		display: flex;
		align-items: center;
		gap: 7px;
		font-size: 11.5px;
		color: var(--text-tertiary);
	}

	.dots {
		display: flex;
		gap: 3.5px;
	}

	i {
		width: 4.5px;
		height: 4.5px;
		border-radius: 50%;
		background: var(--accent);
		animation: wave 1s ease-in-out infinite;
	}

	i:nth-child(2) {
		animation-delay: 0.18s;
	}

	i:nth-child(3) {
		animation-delay: 0.36s;
	}

	@keyframes wave {
		0%,
		100% {
			opacity: 0.25;
		}
		50% {
			opacity: 1;
		}
	}
</style>
