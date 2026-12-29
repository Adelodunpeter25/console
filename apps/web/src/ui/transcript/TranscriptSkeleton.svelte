<script lang="ts">
	import Skeleton from "../components/Skeleton.svelte";

	const turns = [
		{ user: 280, lines: ["92%", "84%", "60%"] },
		{ user: 200, lines: ["88%", "70%"] },
	];
</script>

<div class="skeleton" aria-hidden="true">
	{#each turns as turn}
		<div class="turn">
			<div class="user"><Skeleton width="{turn.user}px" height={38} radius={14} /></div>
			<div class="lines">
				{#each turn.lines as width}<Skeleton {width} height={14} radius={6} />{/each}
			</div>
		</div>
	{/each}
</div>

<style>
	.skeleton {
		display: flex;
		flex-direction: column;
		gap: 28px;
	}

	.turn {
		display: flex;
		flex-direction: column;
		gap: 16px;
	}

	.user {
		display: flex;
		justify-content: flex-end;
	}

	.lines {
		display: flex;
		flex-direction: column;
		gap: 10px;
	}
</style>
