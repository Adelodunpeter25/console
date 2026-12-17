import { handleRelay } from "./relay/routes.ts";

export { Tunnel } from "./relay/tunnel.ts";

// Modules of the control plane. Each one owns a slice of the URL space and
// returns 404 for the rest; the relay is last because it also owns /<name>/....
// Account, enrollment and artifact modules mount ahead of it (see
// docs/plan/cloudflare-account-control-plane.md).
export default {
	async fetch(request: Request): Promise<Response> {
		const url = new URL(request.url);
		if (url.pathname === "/") return Response.json({ service: "console control plane", modules: ["relay"] });
		return handleRelay(request);
	},
} satisfies ExportedHandler;
