const SHOW_MS = 300;
const HIDE_MS = 150;

export type HoveredChip = { path: string; anchor: DOMRect };

/**
 * Which chip a card is open for. A card opens after the pointer has rested on a chip for 300 ms, stays
 * while the pointer is on the chip or on the card, closes 150 ms after it leaves both, and at once on
 * scroll or click.
 */
export function chipHover() {
	let shown = $state.raw<HoveredChip>();
	let onChip: HoveredChip | undefined;
	let onCard = false;
	let timer: ReturnType<typeof setTimeout> | undefined;

	const retarget = () => {
		clearTimeout(timer);
		const target = onChip ?? (onCard ? shown : undefined);
		if (target?.path === shown?.path && !!target === !!shown) return;
		timer = setTimeout(() => (shown = target), target ? SHOW_MS : HIDE_MS);
	};

	return {
		get shown() {
			return shown;
		},
		/** The pointer is on this chip, or on none. */
		chip(next: HoveredChip | undefined) {
			if (onChip?.path === next?.path && !!onChip === !!next) return;
			onChip = next;
			retarget();
		},
		card(on: boolean) {
			if (onCard === on) return;
			onCard = on;
			retarget();
		},
		dismiss() {
			clearTimeout(timer);
			onChip = undefined;
			onCard = false;
			shown = undefined;
		},
	};
}
