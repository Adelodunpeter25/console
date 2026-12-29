/** The Svelte store contract, so a UI can read these with `$store`. */
export interface Readable<T> {
	/** Calls `run` with the current value now and with every later one; returns the unsubscribe. */
	subscribe(run: (value: T) => void): () => void;
	get(): T;
}

export class Store<T> implements Readable<T> {
	#value: T;
	#runs = new Set<{ run: (value: T) => void }>();

	constructor(value: T) {
		this.#value = value;
	}

	get = () => this.#value;

	set = (value: T) => {
		if (Object.is(value, this.#value)) return;
		this.#value = value;
		for (const subscriber of [...this.#runs]) {
			// A subscriber may have set a newer value or left while this one went round.
			if (!Object.is(this.#value, value)) return;
			if (this.#runs.has(subscriber)) subscriber.run(value);
		}
	};

	update = (change: (value: T) => T) => this.set(change(this.#value));

	subscribe = (run: (value: T) => void) => {
		const subscriber = { run };
		this.#runs.add(subscriber);
		run(this.#value);
		return () => {
			this.#runs.delete(subscriber);
		};
	};
}

/** A value computed from other stores. It follows them only while something subscribes. */
export function derived<T>(sources: readonly Readable<unknown>[], compute: () => T): Readable<T> {
	const store = new Store(compute());
	let stops: (() => void)[] = [];
	let count = 0;
	return {
		get: () => (count ? store.get() : compute()),
		subscribe(run) {
			if (count === 0) {
				let ready = false;
				const refresh = () => {
					if (ready) store.set(compute());
				};
				stops = sources.map((source) => source.subscribe(refresh));
				ready = true;
				refresh();
			}
			count += 1;
			const stop = store.subscribe(run);
			let active = true;
			return () => {
				if (!active) return;
				active = false;
				stop();
				count -= 1;
				if (count > 0) return;
				for (const leave of stops) leave();
				stops = [];
			};
		},
	};
}
