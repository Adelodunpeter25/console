<script lang="ts">
	import BrandMark from "./components/BrandMark.svelte";
	import Button from "./components/Button.svelte";
	import InlineError from "./components/InlineError.svelte";
	import PasswordField from "./components/PasswordField.svelte";
	import TextField from "./components/TextField.svelte";

	let {
		creating,
		busy,
		error,
		onSubmit,
		onToggleMode,
	}: {
		creating: boolean;
		busy: boolean;
		error?: string;
		onSubmit: (fields: { name: string; email: string; password: string }) => void;
		onToggleMode: () => void;
	} = $props();

	let name = $state("");
	let email = $state("");
	let password = $state("");
</script>

<main class="screen">
	<div class="middle">
		<form
			class="card"
			onsubmit={(event) => {
				event.preventDefault();
				onSubmit({ name, email, password });
			}}
		>
			<BrandMark />
			<h1>Console</h1>
			<p class="subtitle">{creating ? "Create your account" : "Sign in to see your servers"}</p>

			{#if creating}
				<TextField label="Name" bind:value={name} placeholder="Ada Lovelace" autocomplete="name" />
			{/if}
			<TextField
				label="Email"
				bind:value={email}
				type="email"
				placeholder="you@example.com"
				autocomplete="email"
			/>
			<PasswordField
				label="Password"
				bind:value={password}
				placeholder="Password"
				autocomplete={creating ? "new-password" : "current-password"}
			/>

			{#if error}<InlineError>{error}</InlineError>{/if}

			<Button type="submit" {busy}>
				{busy ? "Please wait…" : creating ? "Create account" : "Sign in"}
			</Button>
		</form>
	</div>

	<button type="button" class="toggle" onclick={onToggleMode}>
		<span class="prompt">{creating ? "Already have an account?" : "Don't have an account?"}</span>
		<strong>{creating ? "Sign in" : "Sign up"}</strong>
	</button>
</main>

<style>
	.screen {
		flex: 1;
		display: flex;
		flex-direction: column;
		min-height: 100vh;
	}

	.middle {
		flex: 1;
		display: flex;
		align-items: center;
		justify-content: center;
	}

	.card {
		display: flex;
		flex-direction: column;
		gap: 14px;
		width: 380px;
		max-width: 100%;
		padding: 40px 8px;
	}

	h1 {
		margin: 10px 0 0;
		font-size: 30px;
		font-weight: 700;
		letter-spacing: -0.02em;
	}

	.subtitle {
		margin: -14px 0 10px;
		font-size: 14px;
		color: var(--text-secondary);
	}

	.toggle {
		display: flex;
		justify-content: center;
		gap: 5px;
		padding: 18px 0 22px;
		border: 0;
		background: transparent;
		font-size: 13px;
		cursor: pointer;
	}

	.prompt {
		color: var(--text-secondary);
	}

	strong {
		font-weight: 600;
	}
</style>
