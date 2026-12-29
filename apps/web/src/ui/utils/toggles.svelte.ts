import type { KeyValueStorage } from "$lib/index.ts";

/** Which groups the user folded or opened, remembered in storage under `key`. */
export function createToggles(storage: KeyValueStorage, key: string) {
	const load = (): Record<string, boolean> => {
		try {
			return JSON.parse(storage.getItem(key) ?? "{}") ?? {};
		} catch {
			return {};
		}
	};
	let chosen = $state<Record<string, boolean>>(load());

	return {
		/** `fallback` is what the group does until the user chooses. */
		isCollapsed: (name: string, fallback: boolean) => chosen[name] ?? fallback,
		toggle(name: string, fallback: boolean) {
			chosen[name] = !(chosen[name] ?? fallback);
			storage.setItem(key, JSON.stringify(chosen));
		},
	};
}
