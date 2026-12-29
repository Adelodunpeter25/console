/** Waits, or throws the signal's reason as soon as it aborts. */
export function sleep(ms: number, signal?: AbortSignal): Promise<void> {
	return new Promise((resolve, reject) => {
		if (signal?.aborted) {
			reject(signal.reason);
			return;
		}
		const stop = () => {
			clearTimeout(timer);
			reject(signal?.reason);
		};
		const timer = setTimeout(() => {
			signal?.removeEventListener("abort", stop);
			resolve();
		}, ms);
		signal?.addEventListener("abort", stop, { once: true });
	});
}

/** Aborts a request after `ms` without a byte. Every `touch` starts the wait again. */
export class IdleTimer {
	readonly #controller = new AbortController();
	readonly #outer?: AbortSignal;
	#timer?: ReturnType<typeof setTimeout>;
	#ms: number;
	#idle = false;

	constructor(ms: number, outer?: AbortSignal) {
		this.#ms = ms;
		this.#outer = outer;
		if (outer?.aborted) this.#follow();
		else outer?.addEventListener("abort", this.#follow, { once: true });
		this.touch();
	}

	get signal() {
		return this.#controller.signal;
	}

	/** Whether silence, not the caller, stopped the request. */
	get idle() {
		return this.#idle;
	}

	touch(ms = this.#ms) {
		this.#ms = ms;
		clearTimeout(this.#timer);
		if (ms === Number.POSITIVE_INFINITY || this.signal.aborted) return;
		this.#timer = setTimeout(() => {
			this.#idle = true;
			this.#controller.abort();
		}, ms);
	}

	/** Stops the clock and closes the connection if it is still open. */
	end() {
		clearTimeout(this.#timer);
		this.#outer?.removeEventListener("abort", this.#follow);
		this.#controller.abort();
	}

	#follow = () => {
		clearTimeout(this.#timer);
		this.#controller.abort(this.#outer?.reason);
	};
}

/** A wait that ends early when something says there is no reason to go on waiting. */
export class Pause {
	#wake?: () => void;

	async wait(ms: number, signal: AbortSignal): Promise<void> {
		const early = new AbortController();
		this.#wake = () => early.abort();
		const stop = () => early.abort();
		signal.addEventListener("abort", stop, { once: true });
		try {
			await sleep(ms, early.signal).catch(() => {});
		} finally {
			signal.removeEventListener("abort", stop);
			this.#wake = undefined;
		}
		signal.throwIfAborted();
	}

	wake() {
		this.#wake?.();
	}
}
