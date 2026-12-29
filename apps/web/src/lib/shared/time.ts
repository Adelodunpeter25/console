const MONTHS = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split(" ");

/** Milliseconds from a Unix timestamp in seconds, milliseconds, microseconds or nanoseconds. */
export function toMillis(timestamp: number): number {
	const magnitude = Math.abs(timestamp);
	if (magnitude >= 1e18) return Math.trunc(timestamp / 1e6);
	if (magnitude >= 1e15) return Math.trunc(timestamp / 1e3);
	if (magnitude >= 1e12) return timestamp;
	return timestamp * 1000;
}

/** "just now", "5m ago", "3h ago", "2d ago", then a bare date like "Aug 12". */
export function formatTimeAgo(timestamp: number, now = Date.now()): string {
	const millis = toMillis(timestamp);
	const seconds = Math.floor(Math.max(now - millis, 0) / 1000);
	if (seconds < 60) return "just now";
	if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`;
	if (seconds < 86_400) return `${Math.floor(seconds / 3600)}h ago`;
	if (seconds < 604_800) return `${Math.floor(seconds / 86_400)}d ago`;
	const date = new Date(millis);
	return `${MONTHS[date.getUTCMonth()]} ${String(date.getUTCDate()).padStart(2, "0")}`;
}

/** A message's local time as "14:03". */
export function formatMessageTime(timestamp: number): string {
	const date = new Date(toMillis(timestamp));
	const pad = (part: number) => String(part).padStart(2, "0");
	return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** Live elapsed label: "37s", "1m 5s", "1h 2m". */
export function formatWorkingElapsed(seconds: number): string {
	const total = Math.max(Math.floor(seconds), 0);
	if (total < 60) return `${total}s`;
	const [big, small, units] =
		total < 3600
			? [Math.floor(total / 60), total % 60, "ms"]
			: [Math.floor(total / 3600), Math.floor((total % 3600) / 60), "hm"];
	return small ? `${big}${units[0]} ${small}${units[1]}` : `${big}${units[0]}`;
}
