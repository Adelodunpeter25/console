import type { Attachment } from "svelte/attachments";
import { tinykeys } from "tinykeys";

/** Key bindings while the element is on the page. `Mod` is Cmd on a Mac and Ctrl elsewhere. */
export const shortcuts =
	(bindings: Record<string, (event: KeyboardEvent) => void>): Attachment<HTMLElement> =>
	(node) =>
		tinykeys(node, bindings);

/** Bindings for the whole window, for keys that work wherever the focus is. */
export const windowShortcuts = (bindings: Record<string, (event: KeyboardEvent) => void>) =>
	tinykeys(window, bindings);
