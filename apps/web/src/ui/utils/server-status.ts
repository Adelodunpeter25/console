import type { ServerStatus } from "$lib/index.ts";

export type ServerLook = { color: string; label: string };

/** The dot and the words for how reachable a server is. */
export const SERVER_LOOK: Record<ServerStatus, ServerLook> = {
	unknown: { color: "var(--text-ghost)", label: "Checking" },
	probing: { color: "var(--text-ghost)", label: "Checking" },
	online: { color: "var(--success)", label: "Online" },
	reconnecting: { color: "var(--warning)", label: "Reconnecting" },
	offline: { color: "var(--danger)", label: "Offline" },
	unauthorized: { color: "var(--danger)", label: "Not allowed" },
	noAddress: { color: "var(--text-ghost)", label: "No web address" },
};
