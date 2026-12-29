// Browsers on another origin (the web client) call this Worker directly. Every
// route authenticates with a bearer token and none uses cookies, so no origin
// has a credential to borrow and any origin may call.
const HEADERS = {
	"access-control-allow-origin": "*",
	"access-control-allow-methods": "GET, POST, PATCH, OPTIONS",
	"access-control-allow-headers": "authorization, content-type",
	"access-control-max-age": "600",
};

export const preflight = (request: Request) =>
	request.method === "OPTIONS" ? new Response(null, { status: 204, headers: HEADERS }) : undefined;

export function withCors(response: Response): Response {
	const out = new Response(response.body, response);
	for (const [name, value] of Object.entries(HEADERS)) out.headers.set(name, value);
	return out;
}
