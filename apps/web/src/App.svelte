<script lang="ts">
	import "@fontsource-variable/inter";
	import "@fontsource-variable/jetbrains-mono";
	import "./ui/theme.css";
	import { app } from "./app.ts";
	import AuthScreen from "./ui/AuthScreen.svelte";

	const account = app.account;

	// The workspace is most of the app. It is fetched when someone is signed in; the login page needs none of it.
	let workspace: Promise<typeof import("./ui/Workspace.svelte")> | undefined;
	const loadWorkspace = () => (workspace ??= import("./ui/Workspace.svelte"));
</script>

{#if $account.status === "signedIn"}
	{#await loadWorkspace() then { default: Workspace }}
		<Workspace name={$account.profile.displayName} email={$account.profile.email} />
	{/await}
{:else}
	<AuthScreen
		busy={$account.status === "busy"}
		error={$account.status === "signedOut" ? $account.error : undefined}
		onSubmit={({ email, password }) => app.account.signIn(email, password)}
	/>
{/if}
