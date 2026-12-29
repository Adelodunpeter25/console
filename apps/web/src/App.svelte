<script lang="ts">
	import "@fontsource-variable/inter";
	import "./ui/theme.css";
	import { app } from "./app.ts";
	import AuthScreen from "./ui/AuthScreen.svelte";

	const account = app.account;

	let creating = $state(false);
</script>

{#if $account.status === "signedIn"}
	<main class="placeholder">
		<p>Signed in as {$account.profile.displayName || $account.profile.email}</p>
		<button type="button" onclick={() => app.account.signOut()}>Sign out</button>
	</main>
{:else}
	<AuthScreen
		{creating}
		busy={$account.status === "busy"}
		error={$account.status === "signedOut" ? $account.error : undefined}
		onSubmit={({ name, email, password }) =>
			creating ? app.account.signUp(name, email, password) : app.account.signIn(email, password)}
		onToggleMode={() => (creating = !creating)}
	/>
{/if}

<style>
	.placeholder {
		flex: 1;
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: 12px;
	}
</style>
