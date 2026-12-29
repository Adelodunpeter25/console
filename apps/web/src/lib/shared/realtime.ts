/**
 * Event-bus policy every client must agree on. Nothing here takes a clock:
 * callers pass elapsed time.
 */

/** How long a server may stay unreachable, with repeated failures, before it reads as offline. */
export const RECONNECT_GRACE_MS = 50_000;

/** Failed attempts needed before the grace window can confirm an outage. */
export const RECONNECT_MIN_FAILURES = 2;

export const RECONNECT_BACKOFF_MAX_MS = 30_000;

/** Three missed pings at the server's default 15 s: dead even if the socket looks open. */
export const BUS_IDLE_TIMEOUT_MS = 45_000;

/**
 * `failures` counts transport failures in the current window and `windowMs` is
 * the time since it began. An HTTP error means the server is reachable, so it
 * must not be counted here.
 */
export function confirmedOffline(failures: number, windowMs: number) {
	return failures >= RECONNECT_MIN_FAILURES && windowMs >= RECONNECT_GRACE_MS;
}

export function nextRetryDelayMs(currentMs: number) {
	return Math.min(currentMs * 2, RECONNECT_BACKOFF_MAX_MS);
}

/** `held` is the last version applied for that entity, if any. */
export function acceptVersion(held: number | undefined, incoming: number) {
	return held === undefined || incoming > held;
}

/** Whether this sign-in wrote the event. An unknown device id never matches. */
export function isOwnOrigin(origin: string | undefined, deviceId: string | undefined) {
	return !!origin && origin === deviceId;
}

/** The chat a message event belongs to; the event id names the message instead. */
export function messageSessionId(data: string): string | undefined {
	try {
		const id = JSON.parse(data)?.sessionId;
		return typeof id === "string" ? id : undefined;
	} catch {
		return undefined;
	}
}
