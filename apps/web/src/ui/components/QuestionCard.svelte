<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { PendingQuestion } from "$lib/index.ts";
	import Markdown from "./Markdown.svelte";

	let {
		question,
		last = true,
		submitting = false,
		onanswer,
		onskip,
	}: {
		question: PendingQuestion;
		last?: boolean;
		submitting?: boolean;
		onanswer: (answer: string | string[]) => void;
		onskip?: () => void;
	} = $props();

	let picked = $state<string[]>([]);
	let custom = $state("");

	const options = $derived(question.options);
	const multi = $derived(question.isMultiSelect);
	const same = (a: string, ...names: string[]) => names.includes(a.toLowerCase());
	// Exactly two options, one that agrees and one that refuses, make an Approve / Deny card.
	const approval = $derived.by(() => {
		if (multi || options.length !== 2) return undefined;
		const yes = options.find((o) => same(o, "approve", "allow"));
		const no = options.find((o) => same(o, "deny", "decline"));
		return yes && no ? { yes, no } : undefined;
	});
	const typed = $derived(custom.trim());
	const hasAnswer = $derived(!!typed || picked.length > 0);

	function toggle(option: string) {
		picked = multi ? (picked.includes(option) ? picked.filter((p) => p !== option) : [...picked, option]) : [option];
	}

	function submit() {
		if (submitting || !hasAnswer) return;
		onanswer(typed ? typed : multi ? picked : picked[0]);
	}
</script>

<div class="card">
	<div class="ask">
		<span class="bot"><Icon name="bot" size={14} /></span>
		<div class="question"><Markdown text={question.question} /></div>
	</div>

	{#if !approval && options.length}
		<div class="options">
			{#each options as option (option)}
				<button type="button" class={["option", picked.includes(option) && "on"]} onclick={() => toggle(option)}>
					<span class={["mark", multi && "square", picked.includes(option) && "checked"]}>
						{#if picked.includes(option)}<Icon name="check" size={9} />{/if}
					</span>
					<span class="option-text"><Markdown text={option} /></span>
				</button>
			{/each}
		</div>
	{/if}

	<input class="custom" bind:value={custom} placeholder={approval ? "Add feedback (optional)" : "Type your own answer"} aria-label="Your answer" onkeydown={(e) => e.key === "Enter" && !approval && submit()} />

	<div class="footer">
		{#if approval}
			<button type="button" class="primary" disabled={submitting} onclick={() => onanswer(approval.yes)}>{approval.yes}</button>
			<button type="button" class="secondary" disabled={submitting} onclick={() => onanswer(typed ? `${approval.no}: ${typed}` : approval.no)}>
				{typed ? `${approval.no} with feedback` : approval.no}
			</button>
		{:else}
			<button type="button" class={["primary", !hasAnswer && "idle"]} disabled={submitting || !hasAnswer} onclick={submit}>{last ? "Submit" : "Continue"}</button>
			{#if question.skippable && onskip}
				<button type="button" class="skip" onclick={onskip}>Skip</button>
			{/if}
		{/if}
	</div>
</div>

<style>
	.card {
		display: flex;
		flex-direction: column;
		gap: 10px;
		width: 100%;
		max-width: 728px;
		margin: 0 auto;
		padding: 14px;
		border: 1px solid rgba(226, 121, 91, 0.35);
		border-radius: 12px;
		background: var(--surface);
		box-shadow: 0 10px 24px rgba(0, 0, 0, 0.45);
	}

	.ask {
		display: flex;
		align-items: flex-start;
		gap: 8px;
		min-width: 0;
	}

	.bot {
		display: flex;
		flex: none;
		margin-top: 2px;
		color: var(--accent);
	}

	.question {
		flex: 1;
		min-width: 0;
	}

	.options {
		display: flex;
		flex-direction: column;
		gap: 4px;
		padding-left: 24px;
	}

	.option {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 7px 10px;
		border: 1px solid var(--border);
		border-radius: 6px;
		background: var(--raised);
		text-align: left;
		cursor: default;
	}

	.on {
		border-color: rgba(226, 121, 91, 0.4);
		background: rgba(226, 121, 91, 0.12);
	}

	.mark {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: 14px;
		height: 14px;
		border: 1px solid var(--text-ghost);
		border-radius: 7px;
		color: var(--on-inverse);
	}

	.square {
		border-radius: 3px;
	}

	.checked {
		border-color: var(--accent);
		background: var(--accent);
	}

	.option-text {
		flex: 1;
		min-width: 0;
	}

	.custom {
		height: 32px;
		margin-left: 24px;
		padding: 0 8px;
		border: 1px solid var(--border);
		border-radius: 7px;
		outline: 0;
		background: var(--inset);
		font-size: 13px;
	}

	.custom:focus {
		border-color: var(--accent);
	}

	.footer {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 4px 0 0 24px;
	}

	.footer button {
		height: 28px;
		border: 0;
		border-radius: 6px;
		font-size: 12px;
		cursor: default;
	}

	.primary {
		padding: 0 14px;
		background: var(--inverse);
		color: var(--on-inverse);
		font-weight: 600;
	}

	.primary:hover:not(:disabled) {
		opacity: 0.85;
	}

	.idle,
	.primary:disabled {
		background: var(--overlay-strong);
		color: var(--text-ghost);
	}

	.secondary {
		padding: 0 14px;
		border: 1px solid var(--border) !important;
		background: var(--raised);
		color: var(--text-secondary);
		font-weight: 500;
	}

	.secondary:hover:not(:disabled) {
		background: var(--hover);
	}

	.skip {
		padding: 0 12px;
		background: transparent;
		color: var(--text-tertiary);
	}

	.skip:hover {
		background: var(--hover);
	}
</style>
