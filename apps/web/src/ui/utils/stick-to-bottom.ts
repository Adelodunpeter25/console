import type { Attachment } from "svelte/attachments";

const NEAR_PX = 80;

/**
 * Keeps a scroll container at its end while its content grows, until the user
 * scrolls up; scrolling back to the end follows again.
 */
export const stickToBottom: Attachment<HTMLElement> = (node) => {
	let pinned = true;

	const follow = () => {
		if (pinned) node.scrollTop = node.scrollHeight;
	};
	const onScroll = () => {
		pinned = node.scrollHeight - node.scrollTop - node.clientHeight < NEAR_PX;
	};

	node.addEventListener("scroll", onScroll, { passive: true });
	const mutations = new MutationObserver(follow);
	mutations.observe(node, { childList: true, subtree: true, characterData: true });
	const resize = new ResizeObserver(follow);
	resize.observe(node);
	follow();

	return () => {
		node.removeEventListener("scroll", onScroll);
		mutations.disconnect();
		resize.disconnect();
	};
};
