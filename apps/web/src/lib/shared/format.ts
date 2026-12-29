/** 999 -> "999", 1000 -> "1k", 4279 -> "4.3k", 1_250_000 -> "1.3M". */
export function formatCompactCount(n: number): string {
	if (n < 1000) return String(n);
	let suffix = n < 1_000_000 ? "k" : "M";
	let tenths = Math.floor(suffix === "k" ? (n + 50) / 100 : (n + 50_000) / 100_000);
	// 999_950 rounds up to 1000.0k, which reads better as 1M.
	if (suffix === "k" && tenths >= 10_000) {
		tenths = 10;
		suffix = "M";
	}
	return `${tenths / 10}${suffix}`;
}

/** 1_000_000 -> "1M", 272_000 -> "272k". */
export function formatContextWindow(contextWindow: number): string {
	return contextWindow >= 1_000_000
		? `${Math.floor(contextWindow / 1_000_000)}M`
		: `${Math.floor(contextWindow / 1000)}k`;
}

/** "gpt-5_mini" -> "Gpt 5 Mini". */
export function formatModelName(modelId: string): string {
	return modelId
		.split(/[-_]/)
		.map((part) => {
			const [first = ""] = part;
			return first.toUpperCase() + part.slice(first.length);
		})
		.join(" ");
}
