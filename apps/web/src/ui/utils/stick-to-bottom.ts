import type { Attachment } from "svelte/attachments";

const NEAR_PX = 80;

export type ScrollFollow = { follow(): void; readonly atBottom: boolean };

/**
 * Keeps a scroll container at its end while its content grows, until the user
 * scrolls up; scrolling back to the end follows again. `onchange` hears when that flips.
 */
export const stickToBottom = (
	onchange?: (atBottom: boolean) => void,
	onready?: (follow: ScrollFollow) => void,
): Attachment<HTMLElement> => (node) => {
	let pinned = true;

	const set = (next: boolean) => {
		if (next === pinned) return;
		pinned = next;
		onchange?.(next);
	};
	const follow = () => {
		if (pinned) node.scrollTop = node.scrollHeight;
	};
	const onScroll = () => set(node.scrollHeight - node.scrollTop - node.clientHeight < NEAR_PX);

	node.addEventListener("scroll", onScroll, { passive: true });
	const mutations = new MutationObserver(follow);
	mutations.observe(node, { childList: true, subtree: true, characterData: true });
	const resize = new ResizeObserver(follow);
	resize.observe(node);
	onready?.({
		follow() {
			pinned = true;
			onchange?.(true);
			node.scrollTo({ top: node.scrollHeight, behavior: "smooth" });
		},
		get atBottom() {
			return pinned;
		},
	});
	follow();

	return () => {
		node.removeEventListener("scroll", onScroll);
		mutations.disconnect();
		resize.disconnect();
	};
};
