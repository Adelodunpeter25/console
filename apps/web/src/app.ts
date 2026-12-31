import { createConsoleWeb } from "$lib/index.ts";
import type { KeyValueStorage } from "$lib/index.ts";

let instance: ReturnType<typeof createConsoleWeb>;

/** Called once by main.ts once IndexedDB storage has loaded. */
export function initApp(storage: KeyValueStorage) {
	instance = createConsoleWeb({
		storage,
		controlPlaneUrl: import.meta.env.VITE_CONTROL_PLANE_URL,
	});
}

export const app: ReturnType<typeof createConsoleWeb> = new Proxy({} as ReturnType<typeof createConsoleWeb>, {
	get(_target, key) {
		if (!instance) throw new Error("App is not initialized");
		const value = Reflect.get(instance, key, instance);
		return typeof value === "function" ? value.bind(instance) : value;
	},
});

// Another tab signing in or out changes the saved sign-in.
addEventListener("storage", () => app.account.sync());
// Coming back online or to the tab: retry at once instead of after the current wait.
addEventListener("online", () => app.wake());
document.addEventListener("visibilitychange", () => {
	if (!document.hidden) app.wake();
});
