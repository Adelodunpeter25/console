<script lang="ts">
	import Icon from "../components/Icon.svelte";
	import Avatar from "../components/Avatar.svelte";
	import IconButton from "../components/IconButton.svelte";
	import { initialOf } from "../utils/initials.ts";

	let {
		name,
		email,
		onsignout,
	}: { name: string; email: string; onsignout: () => void } = $props();
</script>

<div class="footer">
	<Avatar letter={initialOf(name, email)} />
	<div class="who">
		<div class="name">{name || email}</div>
		{#if name}<div class="email">{email}</div>{/if}
	</div>
	<IconButton icon="logout-2" label="Sign out" onclick={onsignout} />
</div>

<style>
	.footer {
		display: flex;
		align-items: center;
		gap: 9px;
		margin-top: auto;
		padding: 10px 6px 2px;
		border-top: 1px solid var(--border);
	}

	.who {
		flex: 1;
		min-width: 0;
	}

	.name,
	.email {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.name {
		font-size: 12.5px;
		font-weight: 600;
	}

	.email {
		font-size: 11px;
		color: var(--text-tertiary);
	}
</style>
