<script lang="ts">
	import Button from "./components/Button.svelte";
	import InlineError from "./components/InlineError.svelte";
	import PasswordField from "./components/PasswordField.svelte";
	import TextField from "./components/TextField.svelte";

	let { busy, error, onSubmit }: { busy: boolean; error?: string; onSubmit: (fields: { email: string; password: string }) => void } = $props();

	let email = $state("");
	let password = $state("");
</script>

<main class="screen">
	<div class="middle">
		<form
			class="card"
			onsubmit={(event) => {
				event.preventDefault();
				onSubmit({ email, password });
			}}
		>
			<h1>Console</h1>
			<p class="subtitle">Sign in to see your servers</p>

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
				autocomplete="current-password"
			/>

			{#if error}<InlineError>{error}</InlineError>{/if}

			<Button type="submit" {busy}>
				{busy ? "Please wait…" : "Sign in"}
			</Button>
		</form>
	</div>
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
		margin: 0;
		font-size: 30px;
		font-weight: 700;
		letter-spacing: -0.02em;
	}

	.subtitle {
		margin: 0 0 10px;
		font-size: 14px;
		color: var(--text-secondary);
	}
</style>
