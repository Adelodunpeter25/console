<script lang="ts">
	let { letter }: { letter: string } = $props();
</script>

<span class="avatar" aria-hidden="true">{letter}</span>

<style>
	.avatar {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: 26px;
		height: 26px;
		border-radius: 50%;
		background: #3b4a5a;
		color: #dbe7f3;
		font-size: 11px;
		font-weight: 700;
	}
</style>
