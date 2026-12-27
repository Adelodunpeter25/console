import { validName } from "./names.ts";
import { register } from "./register.ts";
import { tunnel } from "./tunnels.ts";

const COOKIE = "relay_port";
const COOKIE_RE = new RegExp(`(?:^|;\\s*)${COOKIE}=([^;]+)`);
const TAG_RE = /^p-[0-9a-f]{8}$/;
const TAG_PATH = /^\/([^/]+)\/(p-[0-9a-f]{8})(?:\/|$)/;

function cookieTarget(request: Request): { name: string; tag: string } | undefined {
	const m = COOKIE_RE.exec(request.headers.get("cookie") ?? "");
	const [name = "", tag = ""] = (m?.[1] ?? "").split("/");
	return validName(name) && TAG_RE.test(tag) ? { name, tag } : undefined;
}

// Dev servers use absolute paths (/assets/x.js) that ignore the /<name>/p-<tag>/ prefix.
// Opening a port URL remembers it in a cookie, and any other path from that browser is
// routed to the same port. One port at a time per browser.
function withCookie(res: Response, name: string, tag: string): Response {
	if (res.status === 101) return res;
	const out = new Response(res.body, res);
	out.headers.append(
		"set-cookie",
		`${COOKIE}=${name}/${tag}; Path=/; Max-Age=86400; Secure; HttpOnly; SameSite=Lax`,
	);
	return out;
}

const notFound = () => new Response("not found", { status: 404 });

// The relay owns /register, /connect/<name>, /<name>/p-<tag>/... and the port cookie.
// Anything else is a 404, so the control plane can mount it as its last module.
export async function handleRelay(request: Request): Promise<Response> {
	const url = new URL(request.url);
	const [, first = "", second = ""] = url.pathname.split("/");

	if (url.pathname === "/register" && request.method === "POST")
		return register(request, url.origin);

	// GET /connect/<name>: the console server's outbound websocket.
	if (first === "connect") return validName(second) ? tunnel(second).fetch(request) : notFound();

	const tagged = TAG_PATH.exec(url.pathname);
	if (tagged && validName(tagged[1]!)) {
		const [match, name, tag] = tagged as unknown as [string, string, string];
		if (match === url.pathname && !match.endsWith("/"))
			return Response.redirect(`${url.origin}${url.pathname}/${url.search}`, 308);
		return withCookie(await tunnel(name).fetch(request), name, tag);
	}

	// An absolute path from a page opened through a port URL.
	const remembered = cookieTarget(request);
	if (remembered) {
		const next = new URL(
			`/${remembered.name}/${remembered.tag}${url.pathname}${url.search}`,
			url.origin,
		);
		return tunnel(remembered.name).fetch(new Request(next, request));
	}
	return notFound();
}
