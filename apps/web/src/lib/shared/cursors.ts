/** Moves the event-bus resume cursor forward, never back. */
export function advanceCursor(current: number | undefined, seq: number | undefined) {
	if (seq === undefined || seq <= 0) return current;
	return current === undefined || seq > current ? seq : current;
}
