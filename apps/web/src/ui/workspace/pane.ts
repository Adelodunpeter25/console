/**
 * What one pane shows. A pane holds a single view and has no tabs: opening a chat
 * replaces the view. Files, diffs and terminals join this union when they exist.
 */
export type PaneView = { kind: "chat"; sessionId: string };
