import { CircleAlert, CircleCheck, CircleDot, Clock, LoaderCircle } from "@lucide/svelte";
import type { RowStatus } from "$lib/shared/session-groups.ts";

export type StatusLook = {
	icon: typeof CircleAlert;
	size: number;
	/** A CSS color variable. */
	color: string;
	label: string;
	spin?: boolean;
};

/** How each chat status reads in the sidebar; a quiet chat is a dot, drawn apart. */
export const STATUS_LOOK: Record<Exclude<RowStatus, "quiet">, StatusLook> = {
	running: { icon: LoaderCircle, size: 16, color: "var(--accent)", label: "Running", spin: true },
	needs_attention: { icon: CircleAlert, size: 15, color: "var(--danger)", label: "Needs attention" },
	unread: { icon: CircleDot, size: 15, color: "var(--accent)", label: "Unread" },
	done: { icon: CircleCheck, size: 17, color: "var(--success)", label: "Done" },
	snoozed: { icon: Clock, size: 15, color: "var(--text-tertiary)", label: "Snoozed" },
};
