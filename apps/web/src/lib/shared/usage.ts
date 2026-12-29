export type UsageTone = "normal" | "warning" | "danger";

/** Rounds an exact half to the even digit, as the other clients do; toFixed rounds it up. */
function fixed(value: number, digits: number): string {
	const halves = value * 2 ** (digits + 1);
	if (halves % 2 === 0 || !Number.isInteger(halves)) return value.toFixed(digits);
	const down = Math.floor(value * 10 ** digits);
	return ((down % 2 === 0 ? down : down + 1) / 10 ** digits).toFixed(digits);
}

export function formatAmount(value: number, unit: string): string {
	switch (unit) {
		case "minutes":
			return value >= 60 ? `${fixed(value / 60, 1)}h` : `${fixed(value, 0)}m`;
		case "tokens":
			if (value >= 1_000_000) return `${fixed(value / 1_000_000, 1)}M`;
			return value >= 1000 ? `${fixed(value / 1000, 1)}K` : fixed(value, 0);
		case "percent":
			return `${fixed(value, 0)}%`;
		case "usd":
			return `$${fixed(value, 2)}`;
		default:
			return fixed(value, 0);
	}
}

export function formatUsageValue(
	used: number | undefined,
	limit: number | undefined,
	unit: string,
	percent: number,
): string {
	if (used === undefined || unit === "percent") return `${fixed(percent, 0)}%`;
	return limit === undefined
		? `${formatAmount(used, unit)} used`
		: `${formatAmount(used, unit)}/${formatAmount(limit, unit)}`;
}

export function limitTone(status: string, percent: number): UsageTone {
	if (percent >= 95 || status === "exhausted") return "danger";
	return percent >= 80 || status === "warning" ? "warning" : "normal";
}

export function contextTone(percent: number, thresholdRatio: number): UsageTone {
	// An unset threshold must not read as "always over".
	const threshold = thresholdRatio > 0 ? Math.min(thresholdRatio * 100, 100) : 90;
	if (Math.min(Math.max(percent, 0), 100) >= threshold) return "danger";
	return percent >= 50 ? "warning" : "normal";
}

export const ringTone = (percent: number) => limitTone("", percent);
