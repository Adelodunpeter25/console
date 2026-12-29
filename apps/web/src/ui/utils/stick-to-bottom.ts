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
	let lastFollow = 0;
	const follow = () => {
		if (!pinned) return;
		lastFollow = Date.now();
		node.scrollTop = node.scrollHeight;
	};
	const onScroll = () => {
		// Content growing under a pinned view is not the reader moving.
		if (pinned && node.scrollHeight - node.scrollTop - node.clientHeight >= NEAR_PX && Date.now() - lastFollow < 100) return;
		set(node.scrollHeight - node.scrollTop - node.clientHeight < NEAR_PX);
	};

	// Scrolling up is the reader's say: let go at once, rather than wait to be 80px away and get pulled back.
	const release = () => set(false);
	const onWheel = (event: WheelEvent) => event.deltaY < 0 && release();
	const onKey = (event: KeyboardEvent) => ["ArrowUp", "PageUp", "Home"].includes(event.key) && release();
	let touchY = 0;
	const onTouchStart = (event: TouchEvent) => (touchY = event.touches[0]?.clientY ?? 0);
	const onTouchMove = (event: TouchEvent) => (event.touches[0]?.clientY ?? 0) > touchY && release();
	node.addEventListener("wheel", onWheel, { passive: true });
	node.addEventListener("keydown", onKey);
	node.addEventListener("touchstart", onTouchStart, { passive: true });
	node.addEventListener("touchmove", onTouchMove, { passive: true });
	node.addEventListener("scroll", onScroll, { passive: true });
	const mutations = new MutationObserver(follow);
	mutations.observe(node, { childList: true, subtree: true, characterData: true });
	const resize = new ResizeObserver(follow);
	resize.observe(node);
	// Images and code that settle late make the content taller without touching the box that scrolls.
	for (const child of node.children) resize.observe(child);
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
		node.removeEventListener("wheel", onWheel);
		node.removeEventListener("keydown", onKey);
		node.removeEventListener("touchstart", onTouchStart);
		node.removeEventListener("touchmove", onTouchMove);
		mutations.disconnect();
		resize.disconnect();
	};
};
