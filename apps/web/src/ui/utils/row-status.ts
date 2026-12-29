import type { RowStatus } from "$lib/shared/session-groups.ts";

export type StatusLook = {
	/** An icon of the desktop's folder. */
	icon: string;
	size: number;
	/** A CSS color variable. */
	color: string;
	label: string;
	spin?: boolean;
};

/** How each chat status reads in the sidebar; a quiet chat is a dot, drawn apart. */
export const STATUS_LOOK: Record<Exclude<RowStatus, "quiet">, StatusLook> = {
	running: { icon: "loading-dot", size: 19, color: "var(--accent)", label: "Running", spin: true },
	needs_attention: { icon: "alert", size: 15, color: "var(--danger)", label: "Needs attention" },
	unread: { icon: "unread", size: 15, color: "var(--accent)", label: "Unread" },
	done: { icon: "done", size: 19, color: "var(--success)", label: "Done" },
	snoozed: { icon: "clock", size: 15, color: "var(--text-tertiary)", label: "Snoozed" },
};
