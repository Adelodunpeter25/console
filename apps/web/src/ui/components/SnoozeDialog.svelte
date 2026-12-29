<script lang="ts">
	import { ChevronLeft, ChevronRight } from "@lucide/svelte";
	import {
		describeDeadline,
		monthCells,
		SNOOZE_TIMES,
		sameDay,
		snoozeDeadline,
		startOfDay,
	} from "$lib/shared/snooze.ts";

	/** Picks the exact moment a chat comes back: a day on a calendar and a time of day. */
	let { onsnooze, onclose }: { onsnooze: (until: number) => void; onclose: () => void } = $props();

	const WEEKDAYS = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

	const today = startOfDay(new Date());
	const tomorrow = new Date(today.getFullYear(), today.getMonth(), today.getDate() + 1);

	let year = $state(tomorrow.getFullYear());
	let month = $state(tomorrow.getMonth());
	let day = $state<Date | undefined>(tomorrow);
	let time = $state<string>(SNOOZE_TIMES[0]);
	let typing = $state(false);
	let field = $state<HTMLInputElement>();

	const title = $derived(new Date(year, month, 1).toLocaleDateString("en-GB", { month: "long", year: "numeric" }));
	// Weeks that are wholly in the past are left out, as on the desktop.
	const weeks = $derived.by(() => {
		const cells = monthCells(year, month);
		const rows: (Date | null)[][] = [];
		for (let at = 0; at < cells.length; at += 7) rows.push(cells.slice(at, at + 7));
		return rows.filter((week) => week.some((cell) => cell && cell >= today));
	});
	const deadline = $derived(snoozeDeadline(day, time));
	const canGoBack = $derived(year > today.getFullYear() || (year === today.getFullYear() && month > today.getMonth()));

	const isSelected = (date: Date) => !!day && sameDay(day, date);

	function shift(by: number) {
		const next = new Date(year, month + by, 1);
		if (next < new Date(today.getFullYear(), today.getMonth(), 1)) return;
		year = next.getFullYear();
		month = next.getMonth();
	}

	function pickDay(date: Date) {
		day = date;
		year = date.getFullYear();
		month = date.getMonth();
	}

	function pickTime(value: string) {
		time = value;
		typing = false;
	}

	function other() {
		typing = true;
		requestAnimationFrame(() => field?.focus());
	}

	function confirm() {
		if ("until" in deadline) {
			onsnooze(deadline.until);
			onclose();
		}
	}
</script>

<svelte:window
	onkeydown={(event) => {
		if (event.key === "Escape") onclose();
		if (event.key === "Enter" && !(event.target instanceof HTMLButtonElement)) confirm();
	}}
/>

<div class="scrim" role="presentation" onmousedown={onclose}>
	<div class="card" role="dialog" aria-label="Snooze until" tabindex="-1" onmousedown={(event) => event.stopPropagation()}>
		<div class="head">
			<strong>{title}</strong>
			<span class="nav">
				<button type="button" aria-label="Previous month" disabled={!canGoBack} onclick={() => shift(-1)}><ChevronLeft size={13} /></button>
				<button type="button" aria-label="Next month" onclick={() => shift(1)}><ChevronRight size={13} /></button>
			</span>
		</div>

		<div class="calendar">
			<div class="row">{#each WEEKDAYS as name (name)}<span class="weekday">{name}</span>{/each}</div>
			{#each weeks as week, index (index)}
				<div class="row">
					{#each week as cell, at (at)}
						{#if cell}
							<button
								type="button"
								class={["day", isSelected(cell) && "selected", !isSelected(cell) && sameDay(cell, today) && "today", cell < today && !isSelected(cell) && "past"]}
								disabled={cell < today}
								aria-pressed={isSelected(cell)}
								aria-label={cell.toDateString()}
								onclick={() => pickDay(cell)}>{cell.getDate()}</button
							>
						{:else}
							<span class="blank"></span>
						{/if}
					{/each}
				</div>
			{/each}
		</div>

		<hr />

		<div class="times">
			{#each SNOOZE_TIMES as value (value)}
				<button type="button" class={["time", !typing && time === value && "active"]} onclick={() => pickTime(value)}>{value}</button>
			{/each}
			<button type="button" class={["time", typing && "active"]} onclick={other}>Other</button>
		</div>

		{#if typing}
			<input class="typed" bind:this={field} bind:value={time} placeholder="09:00" aria-label="Time" />
		{/if}

		<button type="button" class={["confirm", "until" in deadline ? "valid" : "invalid"]} aria-disabled={!("until" in deadline)} onclick={confirm}>
			{"until" in deadline ? describeDeadline(deadline.until) : deadline.error}
		</button>
	</div>
</div>

<style>
	.scrim {
		position: fixed;
		inset: 0;
		z-index: 60;
		display: flex;
		align-items: flex-start;
		justify-content: center;
		padding-top: 96px;
		background: var(--backdrop);
	}

	.card {
		display: flex;
		flex-direction: column;
		gap: 12px;
		width: 294px;
		padding: 14px;
		border: 1px solid var(--border-strong);
		border-radius: 14px;
		background: var(--raised);
		box-shadow: 0 24px 64px rgba(0, 0, 0, 0.6);
		outline: 0;
	}

	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
	}

	.head strong {
		font-size: 14px;
		font-weight: 600;
	}

	.nav {
		display: flex;
		gap: 4px;
	}

	.nav button {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 26px;
		height: 26px;
		padding: 0;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--text-secondary);
		cursor: pointer;
	}

	.nav button:hover:not(:disabled) {
		background: var(--hover);
	}

	.nav button:disabled {
		opacity: 0.35;
		cursor: default;
	}

	.calendar {
		display: flex;
		flex-direction: column;
		gap: 2px;
	}

	.row {
		display: flex;
		gap: 2px;
	}

	.weekday {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 36px;
		height: 22px;
		font-size: 11px;
		color: var(--text-ghost);
	}

	.blank {
		width: 36px;
		height: 32px;
	}

	.day {
		width: 36px;
		height: 32px;
		padding: 0;
		border: 0;
		border-radius: 7px;
		background: transparent;
		font-size: 12.5px;
		color: var(--text);
		cursor: pointer;
	}

	.day:hover:not(.selected):not(:disabled) {
		background: var(--hover);
	}

	.day.selected {
		background: var(--text);
		color: var(--canvas);
		font-weight: 600;
	}

	.day.today {
		color: var(--accent);
		font-weight: 600;
	}

	.day.past {
		color: var(--text-ghost);
	}

	.day:disabled {
		cursor: default;
	}

	hr {
		height: 1px;
		margin: 0;
		border: 0;
		background: var(--border);
	}

	.times {
		display: flex;
		gap: 6px;
	}

	.time {
		flex: 1;
		height: 30px;
		border: 0;
		border-radius: 8px;
		background: var(--overlay-strong);
		font-size: 12px;
		color: var(--text);
		cursor: pointer;
	}

	.time.active {
		background: var(--text);
		color: var(--canvas);
	}

	.typed {
		height: 32px;
		padding: 0 10px;
		border: 1px solid var(--border-strong);
		border-radius: 8px;
		outline: 0;
		background: var(--inset);
		font-size: 13px;
	}

	.confirm {
		height: 34px;
		border: 0;
		border-radius: 8px;
		font-size: 12.5px;
		font-weight: 600;
	}

	.confirm.valid {
		background: var(--text);
		color: var(--canvas);
		cursor: pointer;
	}

	.confirm.invalid {
		background: var(--overlay-strong);
		color: var(--warning);
		cursor: default;
	}
</style>
