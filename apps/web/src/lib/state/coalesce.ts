/**
 * Runs `work` when called. Calls that arrive while it runs become one more run
 * after it, so a burst of changes costs two requests at most.
 */
export function coalesce(work: () => Promise<void>): () => Promise<void> {
	let running: Promise<void> | undefined;
	let again = false;
	return () => {
		if (running) {
			again = true;
			return running;
		}
		running = (async () => {
			try {
				do {
					again = false;
					await work();
				} while (again);
			} finally {
				running = undefined;
			}
		})();
		return running;
	};
}
