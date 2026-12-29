<script lang="ts">
	import "@fontsource-variable/inter";
	import "@fontsource-variable/jetbrains-mono";
	import "./ui/theme.css";
	import { app } from "./app.ts";
	import AuthScreen from "./ui/AuthScreen.svelte";
	import Workspace from "./ui/Workspace.svelte";

	const account = app.account;

	let creating = $state(false);
</script>

{#if $account.status === "signedIn"}
	<Workspace name={$account.profile.displayName} email={$account.profile.email} />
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
