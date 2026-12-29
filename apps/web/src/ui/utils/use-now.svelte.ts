/** The current time as a rune, ticking while `active` is true. */
export function useNow(active: () => boolean, intervalMs = 1000): { readonly current: number } {
	let now = $state(Date.now());
	$effect(() => {
		if (!active()) return;
		now = Date.now();
		const timer = setInterval(() => (now = Date.now()), intervalMs);
		return () => clearInterval(timer);
	});
	return {
		get current() {
			return now;
		},
	};
}
