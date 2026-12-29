/**
 * Moves the event-bus resume cursor forward, never back. The server counts from
 * the time in nanoseconds, which a `number` cannot hold exactly.
 */
export function advanceCursor(current: bigint | undefined, seq: bigint | undefined) {
	if (seq === undefined || seq <= 0n) return current;
	return current === undefined || seq > current ? seq : current;
}

/** The earlier of two positions, from which no change of either list is missed. */
export const earliestCursor = (a: bigint | undefined, b: bigint | undefined) =>
	a !== undefined && b !== undefined && b < a ? b : a;
