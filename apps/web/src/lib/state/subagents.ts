import type { RunEvent } from "$lib/core/types/events.ts";

/** A helper agent the current run started. */
export type Subagent = {
	id: string;
	/** The tool call that started it. */
	callId?: string;
	name: string;
	role: string;
	prompt: string;
	status: string;
	summary?: string;
	error?: string;
	activities: {
		callId?: string;
		toolName?: string;
		args: unknown;
		status: string;
		error?: string;
	}[];
};

type SubagentEvent = Extract<
	RunEvent,
	{ type: "subagentStart" | "subagentActivity" | "subagentEnd" }
>;

export function updateSubagents(list: readonly Subagent[], event: SubagentEvent): Subagent[] {
	const shown = list.find(({ id }) => id === event.id);
	const change = (next: Partial<Subagent>) =>
		list.map((agent) => (agent === shown ? { ...agent, ...next } : agent));
	switch (event.type) {
		case "subagentStart": {
			const { id, callId, name, role, prompt } = event;
			if (shown) return change({ name, role, prompt, status: "running" });
			return [...list, { id, callId, name, role, prompt, status: "running", activities: [] }];
		}
		case "subagentActivity": {
			if (!shown) return [...list];
			const { callId, toolName, args, status, error } = event;
			const isKnown = shown.activities.some((step) => step.callId === callId);
			return change({
				activities: isKnown
					? shown.activities.map((step) =>
							step.callId === callId ? { ...step, status, error: error ?? step.error } : step,
						)
					: [...shown.activities, { callId, toolName, args, status, error }],
			});
		}
		case "subagentEnd": {
			// A finished one is part of the transcript; only a failure is worth keeping in view.
			if (event.status === "completed") return list.filter((agent) => agent !== shown);
			const { status, summary, error } = event;
			return change({
				status,
				summary: summary ?? shown?.summary,
				error: error ?? shown?.error,
			});
		}
	}
}
