import { env } from "cloudflare:workers";
import { generateName, validName } from "./names.ts";
import {
	authenticateServer,
	claimServerRelay,
	releaseServerRelay,
	serverRelayBinding,
} from "../account/routes.ts";

async function sha256Hex(s: string): Promise<string> {
	const d = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s));
	return Array.from(new Uint8Array(d), (b) => b.toString(16).padStart(2, "0")).join("");
}

const stub = (name: string, locationHint?: DurableObjectLocationHint) =>
	env.TUNNEL.get(env.TUNNEL.idFromName(name), locationHint ? { locationHint } : undefined);

// A tunnel's Durable Object is created once, wherever it is first used, and never
// moves. Hinting the caller's region at registration puts it near the console
// server, which is where every request has to end up.
function hintFor(cf: IncomingRequestCfProperties | undefined): DurableObjectLocationHint | undefined {
	const lon = Number(cf?.longitude ?? NaN);
	switch (cf?.continent) {
		case "AF": return "afr";
		case "SA": return "sam";
		case "OC": return "oc";
		case "AS": return cf.country && ["AE", "SA", "QA", "KW", "BH", "OM", "IL", "JO", "TR", "IQ", "IR"].includes(cf.country) ? "me" : "apac";
		case "EU": return lon > 20 ? "eeur" : "weur";
		case "NA": return lon < -100 ? "wnam" : "enam";
	}
	return undefined;
}

// Claims `name` for a new token. The Durable Object for a name is a single writer,
// so a 409 here means someone else already owns it.
async function claim(name: string, token: string, hint?: DurableObjectLocationHint): Promise<{ ok: boolean; colo?: string }> {
	const res = await stub(name, hint).fetch("https://do/init", { method: "POST", body: await sha256Hex(token) });
	return { ok: res.ok, colo: res.headers.get("x-relay-do") ?? undefined };
}

async function register(request: Request, origin: string): Promise<Response> {
	// Only an enrolled server may claim a name, authenticated by its server
	// secret. The name then belongs to that server until it releases it.
	const auth = await authenticateServer(request);
	if (!auth) return Response.json({ error: "server credentials required" }, { status: 401 });

	let want: string | undefined;
	try {
		const body = (await request.json()) as { name?: unknown };
		if (typeof body?.name === "string") want = body.name.trim().toLowerCase();
	} catch {} // empty body = generate a name

	const hint = hintFor((request as Request & { cf?: IncomingRequestCfProperties }).cf);
	const bytes = crypto.getRandomValues(new Uint8Array(32));
	const token = btoa(String.fromCharCode(...bytes)).replace(/[+/=]/g, (c) => ({ "+": "-", "/": "_", "=": "" })[c]!);
	const tokenHash = await sha256Hex(token);

	// A server that already holds a name keeps it: re-issue its token rather
	// than allocating a second name. Existing tunnels keep working because
	// the Tunnel DO still keys on the old token until the server reconnects
	// with the new one — so only re-claim when the tunnel is actually gone.
	const held = await serverRelayBinding(auth.accountId, auth.serverId);
	if (held && (want === undefined || want === held.name)) {
		if (validName(held.name)) {
			const c = await claim(held.name, token, hint);
			if (c.ok) {
				await claimServerRelay(auth.accountId, auth.serverId, held.name, tokenHash);
				return Response.json({ name: held.name, token, url: `${origin}/${held.name}`, hint, colo: c.colo });
			}
			// Tunnel still owned by the old token: tell the server to keep
			// using the identity it already has instead of rotating silently.
			return Response.json({ error: "already registered", name: held.name }, { status: 409 });
		}
		await releaseServerRelay(auth.accountId, auth.serverId, held.name);
	}

	if (want !== undefined) {
		if (!validName(want)) return Response.json({ error: "invalid name: use 3-32 lowercase letters, digits or dashes" }, { status: 400 });
		const c = await claim(want, token, hint);
		if (!c.ok) return Response.json({ error: "name taken" }, { status: 409 });
		if (!(await claimServerRelay(auth.accountId, auth.serverId, want, tokenHash))) {
			return Response.json({ error: "name taken" }, { status: 409 });
		}
		return Response.json({ name: want, token, url: `${origin}/${want}`, hint, colo: c.colo });
	}
	for (let i = 0; i < 8; i++) {
		const name = generateName();
		const c = await claim(name, token, hint);
		if (c.ok) {
			if (!(await claimServerRelay(auth.accountId, auth.serverId, name, tokenHash))) continue;
			return Response.json({ name, token, url: `${origin}/${name}`, hint, colo: c.colo });
		}
	}
	return Response.json({ error: "could not allocate a name, retry" }, { status: 503 });
}

const COOKIE = "relay_port";
const TAG_PATH = /^\/([^/]+)\/(p-[0-9a-f]{8})(?:\/|$)/;

function cookieTarget(request: Request): { name: string; tag: string } | undefined {
	const m = new RegExp(`(?:^|;\\s*)${COOKIE}=([^;]+)`).exec(request.headers.get("cookie") ?? "");
	const [name = "", tag = ""] = (m?.[1] ?? "").split("/");
	return validName(name) && /^p-[0-9a-f]{8}$/.test(tag) ? { name, tag } : undefined;
}

// Dev servers use absolute paths (/assets/x.js) that ignore the /<name>/p-<tag>/ prefix.
// Opening a port URL remembers it in a cookie, and any other path from that browser is
// routed to the same port. One port at a time per browser.
function withCookie(res: Response, name: string, tag: string): Response {
	if (res.status === 101) return res;
	const out = new Response(res.body, res);
	out.headers.append("set-cookie", `${COOKIE}=${name}/${tag}; Path=/; Max-Age=86400; Secure; HttpOnly; SameSite=Lax`);
	return out;
}

// The relay owns /register, /connect/<name>, /<name>/p-<tag>/... and the port cookie.
// Anything else is a 404, so the control plane can mount it as its last module.
export async function handleRelay(request: Request): Promise<Response> {
	const url = new URL(request.url);
	const [, first = "", second = ""] = url.pathname.split("/");

	if (url.pathname === "/register" && request.method === "POST") return register(request, url.origin);

	// GET /connect/<name>: the console server's outbound websocket.
	if (first === "connect") return validName(second) ? stub(second).fetch(request) : new Response("not found", { status: 404 });

	if (validName(first) && /^\/[^/]+\/p-[0-9a-f]{8}$/.test(url.pathname)) {
		return Response.redirect(`${url.origin}${url.pathname}/${url.search}`, 308);
	}

	const tagged = TAG_PATH.exec(url.pathname);
	if (tagged && validName(tagged[1]!)) {
		const name = tagged[1]!;
		const tag = tagged[2]!;
		return withCookie(await stub(name).fetch(request), name, tag);
	}

	// An absolute path from a page opened through a port URL.
	const remembered = cookieTarget(request);
	if (remembered) {
		const next = new URL(`/${remembered.name}/${remembered.tag}${url.pathname}${url.search}`, url.origin);
		return stub(remembered.name).fetch(new Request(next, request));
	}
	return new Response("not found", { status: 404 });
}
