import { handleAccount } from "./account/routes/index.ts";
import { preflight, withCors } from "./cors.ts";

export { Account } from "./account/account_do.ts";
export { Directory } from "./account/directory.ts";

// Modules of the control plane. Each one owns a slice of the URL space and
// returns 404 for the rest (see docs/plan/cloudflare-account-control-plane.md).
async function route(request: Request): Promise<Response> {
	const url = new URL(request.url);
	if (url.pathname === "/")
		return Response.json({ service: "console control plane", modules: ["account"] });
	try {
		return (await handleAccount(request)) ?? new Response("not found", { status: 404 });
	} catch (e) {
		console.error("unhandled", e);
		return Response.json(
			{ error: { code: "internal", message: "Something went wrong." } },
			{ status: 500 },
		);
	}
}

export default {
	async fetch(request: Request): Promise<Response> {
		return preflight(request) ?? withCors(await route(request));
	},
} satisfies ExportedHandler;
