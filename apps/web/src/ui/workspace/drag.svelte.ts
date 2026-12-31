import type { WorkspaceTab } from "$lib/state/workspace.ts";

/** One tab being dragged between panes; the leaves read it to show drop zones. */
export const drag = $state<{ tab?: WorkspaceTab; fromPaneId?: string }>({});

/** The zone a leaf is under the pointer: left, right or centre. */
export const hover = $state<{ paneId?: string; zone?: "left" | "right" | "centre" }>({});

export function startDrag(tab: WorkspaceTab, fromPaneId?: string) {
	drag.tab = tab;
	drag.fromPaneId = fromPaneId;
}

export function endDrag() {
	drag.tab = undefined;
	drag.fromPaneId = undefined;
	hover.paneId = undefined;
	hover.zone = undefined;
}
