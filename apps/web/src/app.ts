import { createConsoleWeb } from "$lib/index.ts";

export const app = createConsoleWeb({
	storage: localStorage,
	controlPlaneUrl: import.meta.env.VITE_CONTROL_PLANE_URL,
});

// Another tab signing in or out changes the saved sign-in.
addEventListener("storage", () => app.account.sync());

// Coming back online or to the tab: retry at once instead of after the current wait.
addEventListener("online", () => app.wake());
document.addEventListener("visibilitychange", () => {
	if (!document.hidden) app.wake();
});
