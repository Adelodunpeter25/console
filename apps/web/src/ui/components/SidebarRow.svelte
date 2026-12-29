<script lang="ts">
	import Icon from "./Icon.svelte";
	import type { RowStatus } from "$lib/shared/session-groups.ts";
	import StatusIcon from "./StatusIcon.svelte";

	let {
		title,
		status,
		active = false,
		settled = false,
		pending = false,
		draft = false,
		automation = false,
		webhook = false,
		dim = false,
		checkout,
		renaming = false,
		onclick,
		onrename,
		oncancel,
	}: {
		title: string;
		status: RowStatus;
		active?: boolean;
		settled?: boolean;
		/** The server is still choosing a name. */
		pending?: boolean;
		draft?: boolean;
		/** An automation, or a webhook subscription, is set up in the chat. */
		automation?: boolean;
		webhook?: boolean;
		/** Settled and snoozed chats read as archived. */
		dim?: boolean;
		/** The worktree branch or the box the chat works in. */
		checkout?: { label: string; box: boolean };
		renaming?: boolean;
		onclick: () => void;
		onrename?: (title: string) => void;
		oncancel?: () => void;
	} = $props();

	let name = $state("");
	$effect(() => {
		if (renaming) name = title;
	});

	const focus = (node: HTMLInputElement) => {
		node.focus();
		node.select();
	};
</script>

<div class={["row", active && "active", dim && "dim"]} role="presentation">
	<button type="button" class="main" onclick={renaming ? undefined : onclick} tabindex={renaming ? -1 : 0}>
		<span class="line">
			<StatusIcon {status} {settled} />
			{#if renaming}
				<input
					class="rename"
					bind:value={name}
					{@attach focus}
					aria-label="Rename chat"
					onclick={(event) => event.stopPropagation()}
					onblur={() => onrename?.(name)}
					onkeydown={(event) => {
						event.stopPropagation();
						if (event.key === "Enter") onrename?.(name);
						if (event.key === "Escape") oncancel?.();
					}}
				/>
			{:else}
				<span class={["title", pending && "pending"]}>{pending ? "Generating title…" : title}</span>
			{/if}
			{#if automation || webhook}
				<span class="scheduled" title={automation && webhook ? "Active automation & webhook" : automation ? "Scheduled automation" : "Active webhook subscription"}>
					{#if automation}<Icon name="calendar" size={12} />{:else}<Icon name="zap" size={12} />{/if}
				</span>
			{/if}
			{#if draft}
				<span class="draft" title="Unsent draft"><Icon name="pencil" size={12} /></span>
			{/if}
		</span>
		{#if checkout}
			<span class="checkout">
				{#if checkout.box}<Icon name="box" size={11} />{:else}<Icon name="git-branch" size={11} />{/if}
				<span class="where">{checkout.label}</span>
			</span>
		{/if}
	</button>
</div>

<style>
	.row {
		border-radius: 6px;
	}

	.main {
		display: flex;
		flex-direction: column;
		gap: 2px;
		width: 100%;
		min-height: 36px;
		padding: 6px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		text-align: left;
		cursor: default;
	}

	.row:hover,
	.active {
		background: var(--hover);
	}

	.dim {
		opacity: 0.7;
	}

	.line {
		display: flex;
		align-items: center;
		gap: 6px;
		min-width: 0;
	}

	.title {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: 13.5px;
		font-weight: 500;
		color: var(--text-tertiary);
	}

	.active .title {
		color: var(--text);
	}

	.pending {
		font-style: italic;
	}

	.rename {
		flex: 1;
		min-width: 0;
		height: 22px;
		padding: 0 4px;
		border: 1px solid var(--accent);
		border-radius: 5px;
		outline: 0;
		background: var(--inset);
		font-size: 13.5px;
	}

	.scheduled {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: 20px;
		height: 20px;
		color: var(--accent);
	}

	.draft {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: 20px;
		height: 20px;
		color: var(--text-tertiary);
	}

	.checkout {
		display: flex;
		align-items: center;
		gap: 4px;
		padding-left: 26px;
		font-size: 11px;
		color: var(--text-ghost);
	}

	.where {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
</style>
