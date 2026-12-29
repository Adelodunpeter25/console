const OPEN_MS = 200;
const HIDE_MS = 80;

export type HoveredRow = { id: string; anchor: DOMRect };

/**
 * Which chat row a card is open for. It opens 200 ms after the pointer rests on a row, moves to another
 * row at once while one is open, closes 80 ms after the pointer leaves the row and the card, and stays
 * shut after a click or right-click until the pointer has left the row.
 */
export function rowHover() {
	let shown = $state.raw<HoveredRow>();
	let onRow: HoveredRow | undefined;
	let onCard = false;
	let suppressed = false;
	let timer: ReturnType<typeof setTimeout> | undefined;

	const settle = () => {
		clearTimeout(timer);
		if (onRow && !suppressed) {
			const target = onRow;
			if (shown) shown = target;
			else timer = setTimeout(() => onRow?.id === target.id && !suppressed && (shown = target), OPEN_MS);
			return;
		}
		timer = setTimeout(() => {
			if (!onRow && !onCard) shown = undefined;
		}, HIDE_MS);
	};

	return {
		get shown() {
			return shown;
		},
		row(next: HoveredRow | undefined) {
			if (next?.id !== onRow?.id) suppressed = false;
			onRow = next;
			settle();
		},
		card(on: boolean) {
			onCard = on;
			settle();
		},
		/** The row is being acted on, so the card steps aside until the pointer leaves. */
		dismiss() {
			clearTimeout(timer);
			suppressed = true;
			onCard = false;
			shown = undefined;
		},
	};
}
