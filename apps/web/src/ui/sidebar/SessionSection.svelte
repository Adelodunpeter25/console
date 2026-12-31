<script lang="ts">
	import Icon from "../components/Icon.svelte";
	import type { SessionRow, SidebarSection, Sessions } from "$lib/index.ts";
	import ContextMenu, { type MenuEntry } from "../components/ContextMenu.svelte";
	import GroupHeader from "../components/GroupHeader.svelte";
	import SidebarRow from "../components/SidebarRow.svelte";
	import SnoozeDialog from "../components/SnoozeDialog.svelte";
	import { rowHover } from "../utils/row-hover.svelte.ts";
	import SessionCard from "./SessionCard.svelte";
	import { copyText } from "../utils/clipboard.ts";

	let {
		section,
		collapsed,
		activeId,
		sessions,
		ontoggle,
		onopen,
		onnew,
		ondeleted,
		flat = false,
	}: {
		section: SidebarSection;
		collapsed: boolean;
		activeId?: string;
		sessions: Sessions;
		ontoggle: () => void;
		onopen: (sessionId: string) => void;
		onnew: (projectId: string | undefined) => void;
		ondeleted: (sessionId: string) => void;
		/** Search results come as one list without section headers. */
		flat?: boolean;
	} = $props();

	let renaming = $state<string>();
	const hover = rowHover();
	// A row that goes away under the pointer, as a folded section's do, sends no leave.
	$effect(() => {
		if (collapsed) hover.dismiss();
	});
	/** The chat whose custom snooze time is being picked. */
	let snoozing = $state<string>();

	/** Nine in the morning tomorrow, the usual meaning of "tomorrow" for a snooze. */
	const tomorrow = () => {
		const at = new Date();
		at.setDate(at.getDate() + 1);
		at.setHours(9, 0, 0, 0);
		return at.getTime();
	};
	const later = (minutes: number) => Date.now() + minutes * 60_000;

	function menu({ session, readAction }: SessionRow): MenuEntry[] {
		const pinned = session.pinnedAt !== undefined;
		const settled = session.settledAt !== undefined;
		const snoozed = (session.snoozedUntil ?? 0) > Date.now();
		const { id } = session;
		return [
			{ label: pinned ? "Unpin" : "Pin", icon: "pin", shortcut: "Mod+Shift+P", onselect: () => sessions.pin(id, !pinned) },
			{ label: "Rename", icon: "pencil", onselect: () => (renaming = id) },
			...(readAction === "mark_read"
				? [{ label: "Mark as read", icon: "eye", onselect: () => sessions.markRead(id) }]
				: readAction === "mark_unread"
					? [{ label: "Mark as unread", icon: "mail-unread", onselect: () => sessions.markUnread(id) }]
					: []),
			"separator",
			...(snoozed
				? [{ label: "Unsnooze", icon: "clock", onselect: () => sessions.unsnooze(id) }]
				: settled
					? []
					: [
							{
								label: "Snooze",
								icon: "clock",
								onselect: () => {},
								sub: [
									{ label: "30 minutes", onselect: () => sessions.snooze(id, later(30)) },
									{ label: "1 hour", onselect: () => sessions.snooze(id, later(60)) },
									{ label: "3 hours", onselect: () => sessions.snooze(id, later(180)) },
									{ label: "Tomorrow", onselect: () => sessions.snooze(id, tomorrow()) },
									{ label: "Custom…", onselect: () => (snoozing = id) },
								],
							},
						]),
			{
				label: settled ? "Move to Active" : "Settle",
				icon: settled ? "arrow-up" : "check",
				shortcut: "Mod+Shift+S",
				onselect: () => (settled ? sessions.unsettle(id) : sessions.settle(id)),
			},
			"separator",
			{ label: "Copy session ID", icon: "copy", onselect: () => copyText(id) },
			"separator",
			{
				label: "Delete",
				icon: "trash-bin-minimalistic",
				shortcut: "Mod+Shift+D",
				danger: true,
				onselect: () => {
					void sessions.delete(id);
					ondeleted(id);
				},
			},
		];
	}

	function commit(id: string, title: string) {
		renaming = undefined;
		const current = sessions.find(id)?.title;
		if (title.trim() && title.trim() !== current) void sessions.rename(id, title);
	}
</script>

{#if !flat}
<GroupHeader
	label={section.label}
	count={section.rows.length}
	{collapsed}
	{ontoggle}
	dim={section.kind === "settled"}
	onadd={section.kind === "project" ? () => onnew(section.key.slice("project:".length) === "none" ? undefined : section.key.slice("project:".length)) : undefined}
/>
{/if}
{#if !collapsed}
	{#each section.rows as row (row.session.id)}
		<ContextMenu items={() => menu(row)}>
			<div class={["slot", flat && "flat"]}>
			<div
				role="presentation"
				class="hover"
				onpointerenter={(event) => hover.row({ id: row.session.id, anchor: event.currentTarget.getBoundingClientRect() })}
				onpointerleave={() => hover.row(undefined)}
				onpointerdown={() => hover.dismiss()}
			>
			<SidebarRow
				title={row.session.title}
				status={row.status}
				settled={section.kind === "settled"}
				dim={section.kind === "settled" || section.kind === "snoozed"}
				pending={row.titlePending}
				draft={row.hasDraft}
				automation={row.hasAutomation}
				webhook={row.hasWebhook}
				active={row.session.id === activeId}
				checkout={row.session.worktree?.branch ? { label: row.session.worktree.branch, box: false } : row.session.box?.name ? { label: row.session.box.name, box: true } : undefined}
				renaming={renaming === row.session.id}
				onclick={() => onopen(row.session.id)}
				onrename={(title) => commit(row.session.id, title)}
				oncancel={() => (renaming = undefined)}
			/>
			</div>
			</div>
		</ContextMenu>
	{/each}
{/if}

{#each section.rows.filter((r) => r.session.id === hover.shown?.id && renaming !== r.session.id) as row (row.session.id)}
	{#if hover.shown}
		<SessionCard {row} project={row.project} settled={section.kind === "settled"} anchor={hover.shown.anchor} onenter={() => hover.card(true)} onleave={() => hover.card(false)} />
	{/if}
{/each}

{#if snoozing}
	<SnoozeDialog onsnooze={(until) => snoozing && sessions.snooze(snoozing, until)} onclose={() => (snoozing = undefined)} />
{/if}

<style>
	/* The desktop's row wrapper: 2px under each row and 6px indent. */
	.slot {
		padding: 0 0 2px 6px;
	}

	.slot.flat {
		padding-left: 0;
	}
</style>
