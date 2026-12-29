import type { Readable } from "$lib/index.ts";

/**
 * A store that may change, read as a rune. `$store` only works for a store held
 * in a variable, and the stores here come from a server that can be switched.
 */
export function useReadable<T>(source: () => Readable<T> | undefined): { readonly current: T | undefined } {
	let value = $state.raw<T | undefined>();
	$effect(() => {
		const store = source();
		if (!store) {
			value = undefined;
			return;
		}
		return store.subscribe((next) => {
			value = next;
		});
	});
	return {
		get current() {
			return value;
		},
	};
}
