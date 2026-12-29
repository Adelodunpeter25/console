<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { Composer, Dictation } from "$lib/index.ts";
	import { useReadable } from "../utils/use-readable.svelte.ts";

	/** Dictation, as the desktop shows it: a mic, then a waveform with a stop timer, then a spinner while it is written out. */
	let {
		dictation,
		composer,
		ontext,
	}: { dictation: Dictation; composer: Composer; ontext: (caret: number) => void } = $props();

	const view = useReadable(() => dictation.state);
	const mic = $derived(view.current);

	async function toggle() {
		const text = await dictation.toggle();
		if (!text) return;
		// What is written stays: dictating mid-draft adds to it.
		const existing = composer.state.get().text;
		const end = existing.length;
		ontext(composer.replace(end, end, existing.trim() ? ` ${text}` : text));
	}

	const clock = (secs: number) => `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`;
</script>

{#if mic}
	{#if mic.recording || mic.transcribing}
		<span class="take">
			{#if mic.recording}
				<button type="button" class="cancel" aria-label="Cancel recording" onclick={() => dictation.cancel()}><Icon name="x" size={10} /></button>
			{/if}
			{#if mic.levels.length}
				<span class={["wave", mic.transcribing && "frozen"]} aria-hidden="true">
					{#each mic.levels.slice(-20) as level, index (index)}
						<i style:height="{Math.max(2.4, Math.max(0.02, level) * 25)}px" style:opacity={0.22 + 0.78 * level}></i>
					{/each}
				</span>
			{/if}
			{#if mic.recording}
				<button type="button" class="stop" aria-label="Stop and transcribe" onclick={toggle}>
					<Icon name="stop-filled" size={13} />{clock(mic.elapsedSecs)}
				</button>
			{:else}
				<span class="busy" aria-label="Transcribing"><Icon name="loader-circle" size={13} /></span>
			{/if}
		</span>
	{:else}
		<button
			type="button"
			class="mic"
			disabled={!mic.enabled}
			aria-label="Dictate"
			title={mic.enabled ? "Dictate" : "Set up Speech to Text in Settings › Providers"}
			onclick={toggle}
		>
			<Icon name="mic" size={13} />
		</button>
	{/if}
	{#if mic.error}
		<span class="error">
			{mic.error}
			<button type="button" aria-label="Dismiss" onclick={dictation.dismissError}><Icon name="x" size={9} /></button>
		</span>
	{/if}
{/if}

<style>
	.mic,
	.cancel,
	.stop,
	.error button {
		border: 0;
		background: transparent;
		cursor: default;
	}

	.mic {
		display: flex;
		padding: 5px;
		border-radius: 6px;
		color: var(--text-tertiary);
	}

	.mic:hover:not(:disabled) {
		background: var(--overlay);
	}

	.mic:disabled {
		opacity: 0.35;
	}

	.take {
		display: flex;
		align-items: center;
		gap: 6px;
	}

	.cancel {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 22px;
		height: 22px;
		border-radius: 50%;
		color: var(--text-tertiary);
	}

	.cancel:hover {
		background: var(--overlay);
	}

	.wave {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: 3.2px;
		width: 120px;
		height: 28px;
		padding: 0 8px;
		overflow: hidden;
		border-radius: 8px;
		background: #050505;
	}

	.wave i {
		flex: none;
		width: 2.6px;
		border-radius: 1.3px;
		background: #fff;
	}

	.frozen {
		opacity: 0.45;
	}

	.stop {
		display: flex;
		align-items: center;
		gap: 4px;
		padding: 4px;
		border-radius: 6px;
		background: var(--danger-soft);
		font-size: 11.5px;
		font-weight: 500;
		color: var(--danger);
	}

	.stop:hover {
		opacity: 0.8;
	}

	.busy {
		display: flex;
		padding: 5px;
		color: var(--text-tertiary);
		animation: spin 1s linear infinite;
	}

	.error {
		display: flex;
		align-items: center;
		gap: 4px;
		font-size: 11.5px;
		color: var(--danger);
	}

	.error button {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 16px;
		height: 16px;
		border-radius: 50%;
		color: var(--text-tertiary);
	}

	.error button:hover {
		background: var(--overlay-strong);
	}

	@keyframes spin {
		to {
			transform: rotate(360deg);
		}
	}
</style>
