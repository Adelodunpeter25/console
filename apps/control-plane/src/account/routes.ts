import { env } from "cloudflare:workers";
import { fail, ok, randomToken, readJson, sha256Hex, str } from "../http.ts";
import type { Account, Profile } from "./account_do.ts";
import type { Directory } from "./directory.ts";

var directories = env.DIRECTORY as DurableObjectNamespace<Directory>;
var accounts = env.ACCOUNT as DurableObjectNamespace<Account>;
var directory = () => directories.get(directories.idFromName("global"));
var account = (id: string) => accounts.get(accounts.idFromName(id));

var EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
var normEmail = (s: string) => s.trim().toLowerCase();

var CODE_ALPHABET = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
var CODE_TTL_MS = 10 * 60 * 1000;
var TOKEN_TTL_S = 15 * 60;
var MINUTE = 60_000;
var HOUR = 3600_000;

var clientIp = (r: Request) => r.headers.get("cf-connecting-ip") ?? "unknown";
var normCode = (s: string) => s.toUpperCase().replace(/[^A-Z0-9]/g, "");
var cleanName = (s: string, fallback: string) => s.trim().slice(0, 80) || fallback;
var SECRET_HASH_RE = /^[0-9a-f]{64}$/;

const NODE_ID_RE = /^[0-9a-f]{64}$/;

/** What a client connects to: iroh when the server has a node id, its relay address otherwise. */
function withAddress<T extends { node_id: string; public_url: string }>(s: T) {
	const iroh = NODE_ID_RE.test(s.node_id) ? `console-iroh://${s.node_id}` : "";
	return { ...s, base_url: iroh || s.public_url, iroh_url: iroh, relay_url: s.public_url };
}


/** Startup view of a server: only what token minting needs to match an address. */
function withStartupAddress(s: { id: string; node_id: string; public_url: string }) {
	const iroh = NODE_ID_RE.test(s.node_id) ? `console-iroh://${s.node_id}` : "";
	return { id: s.id, base_url: iroh || s.public_url, iroh_url: iroh, relay_url: s.public_url };
}

var limited = (what: string) => fail(429, "rate_limited", `Too many ${what}. Try again later.`);

function newCode(): string {
	const raw = Array.from(crypto.getRandomValues(new Uint8Array(8)), (b) => CODE_ALPHABET[b % CODE_ALPHABET.length]).join("");
	return `${raw.slice(0, 4)}-${raw.slice(4)}`;
}

async function signup(request: Request): Promise<Response> {
	if (!(await directory().hit(`signup:${clientIp(request)}`, 10, HOUR))) return limited("sign-ups");
	const b = await readJson(request);
	const email = normEmail(str(b.email));
	const password = str(b.password);
	const name = str(b.display_name).trim();
	if (!EMAIL_RE.test(email) || email.length > 254) return fail(400, "invalid_email", "Enter a valid email address.");
	if (password.length < 8 || password.length > 256) return fail(400, "invalid_password", "Password must be 8 to 256 characters.");
	if (!name || name.length > 80) return fail(400, "invalid_display_name", "Enter a display name (up to 80 characters).");

	const id = crypto.randomUUID();
	const dir = directory();
	if (!(await dir.claimEmail(email, id))) return fail(409, "email_taken", "An account with this email already exists.");
	try {
		return ok({ account: await account(id).create(id, email, password, name) }, 201);
	} catch (e) {
		await dir.releaseEmail(email, id);
		throw e;
	}
}

async function login(request: Request): Promise<Response> {
	const b = await readJson(request);
	if (!(await directory().hit(`login:${clientIp(request)}`, 20, 10 * MINUTE))) return limited("sign-in attempts");
	const id = await directory().lookupEmail(normEmail(str(b.email)));
	const session = id ? await account(id).login(str(b.password), request.headers.get("user-agent") ?? "", str(b.device_name), str(b.platform), str(b.device_id)) : null;
	if (!session) return fail(401, "invalid_credentials", "Email or password is incorrect.");
	return ok(session);
}

/** Bearer "<accountId>.<sessionId>.<secret>". */
async function authed(request: Request): Promise<{ profile: Profile; accountId: string; sessionId: string } | undefined> {
	const m = /^Bearer\s+(\S+)$/i.exec(request.headers.get("authorization") ?? "");
	const [accountId, sessionId, secret] = (m?.[1] ?? "").split(".");
	if (!accountId || !sessionId || !secret) return undefined;
	const profile = await account(accountId).authenticate(sessionId, secret);
	return profile ? { profile, accountId, sessionId } : undefined;
}

/** The machine asks to join the account with this email. The reply is identical whether or not the email exists. */
async function enrollRequest(request: Request): Promise<Response> {
	const b = await readJson(request);
	const email = normEmail(str(b.email));
	const secretHash = str(b.secret_hash);
	if (!EMAIL_RE.test(email) || !SECRET_HASH_RE.test(secretHash)) return fail(400, "invalid_request", "Email and secret_hash are required.");
	const dir = directory();
	if (!(await dir.hit(`enroll-ip:${clientIp(request)}`, 10, HOUR)) || !(await dir.hit(`enroll-email:${email}`, 5, HOUR))) return limited("requests");
	const accountId = await dir.lookupEmail(email);
	if (!accountId) {
		return ok({ request: `x.${randomToken(4)}.${randomToken(16)}`, check_code: String(crypto.getRandomValues(new Uint32Array(1))[0]! % 10000).padStart(4, "0"), expires_at: Date.now() + CODE_TTL_MS });
	}
	const r = await account(accountId).requestEnrollment(cleanName(str(b.machine_name), "Unnamed machine"), str(b.platform).slice(0, 40), clientIp(request), secretHash);
	return ok({ request: `${accountId}.${r.id}.${r.secret}`, check_code: r.check_code, expires_at: r.expires_at });
}

async function enrollStatus(request: Request): Promise<Response> {
	const [accountId, id, secret] = (new URL(request.url).searchParams.get("request") ?? "").split(".");
	if (!accountId || !id || !secret) return fail(400, "invalid_request", "Missing request.");
	if (accountId === "x") return ok({ status: "pending" });
	const s = await account(accountId).enrollmentStatus(id, secret);
	if (!s) return fail(404, "not_found", "Unknown request.");
	return ok({ ...s, account_id: accountId });
}

async function enrollRedeem(request: Request): Promise<Response> {
	const b = await readJson(request);
	const secretHash = str(b.secret_hash);
	const code = normCode(str(b.code));
	if (code.length !== 8 || !SECRET_HASH_RE.test(secretHash)) return fail(400, "invalid_request", "Code and secret_hash are required.");
	const dir = directory();
	if (!(await dir.hit(`redeem:${clientIp(request)}`, 10, 10 * MINUTE))) return limited("code attempts");
	const accountId = await dir.takeCode(await sha256Hex(code));
	if (!accountId) return fail(400, "invalid_code", "That code is wrong or expired.");
	const acct = account(accountId);
	const serverId = await acct.createServer(cleanName(str(b.machine_name), "Unnamed machine"), str(b.platform).slice(0, 40), secretHash);
	await dir.indexServer(serverId, accountId);
	return ok({ server_id: serverId, account_id: accountId, account: (await acct.getProfile())?.email }, 201);
}

async function heartbeat(request: Request): Promise<Response> {
	// "<accountId>.<serverId>.<secret>" goes straight to the account; the older
	// "<serverId>.<secret>" needs one extra lookup.
	const m = /^Bearer\s+(?:([0-9a-f-]{36})\.)?([0-9a-f]+)\.(\S+)$/i.exec(request.headers.get("authorization") ?? "");
	if (!m) return fail(401, "unauthorized", "Server credentials required.");
	const accountId = m[1] ?? (await directory().lookupServer(m[2]!));
	const b = await readJson(request);
	const r = accountId
		? await account(accountId).heartbeat(m[2]!, m[3]!, {
				name: str(b.name),
				node_id: str(b.node_id).slice(0, 200),
				public_url: str(b.public_url).slice(0, 500),
				version: str(b.version).slice(0, 40),
				share_internet: b.share_internet === true,
			})
		: null;
	if (!r) return fail(401, "unauthorized", "Server credentials required.");
	return ok({ ...r, account_id: accountId });
}

async function appRoutes(request: Request, pathname: string): Promise<Response> {
	const a = await authed(request);
	if (!a) return fail(401, "unauthorized", "Sign in required.");
	const acct = account(a.accountId);
	const method = request.method;

	if (pathname === "/v1/app/devices" && method === "GET") return ok({ devices: await acct.listDevices(a.sessionId) });

	const device = /^\/v1\/app\/devices\/([^/]+)\/(rename|revoke)$/.exec(pathname);
	if (device && method === "POST") {
		if (device[2] === "rename") {
			const name = str((await readJson(request)).name).trim();
			if (!name || name.length > 80) return fail(400, "invalid_name", "Enter a name (up to 80 characters).");
			const renamed = await acct.renameDevice(decodeURIComponent(device[1]!), name);
			return renamed ? ok({ ok: true }) : fail(404, "not_found", "No such device.");
		}
		const gone = await acct.revokeDevice(decodeURIComponent(device[1]!));
		return gone ? ok({ ok: true }) : fail(404, "not_found", "No such device.");
	}

	if (pathname === "/v1/app/devices/revoke-others" && method === "POST") {
		return ok({ ok: true, revoked: await acct.revokeOtherDevices(a.sessionId) });
	}

	if (pathname === "/v1/app/servers" && method === "GET") return ok({ servers: (await acct.listServers()).map(withAddress) });

	// Startup only: id and addresses, no display fields. Lets a warm start
	// mint server tokens without paying for the full list.
	if (pathname === "/v1/app/server-addresses" && method === "GET") return ok({ servers: (await acct.listServerAddresses()).map(withStartupAddress) });

	const server = /^\/v1\/app\/servers\/([0-9a-f]+)(\/(rename|revoke))?$/.exec(pathname);
	if (server) {
		const id = server[1]!;
		if (!server[2] && method === "GET") {
			const s = await acct.getServer(id);
			return s ? ok({ server: withAddress(s) }) : fail(404, "not_found", "No such server.");
		}
		if (server[3] === "rename" && method === "POST") {
			const name = str((await readJson(request)).name).trim();
			if (!name || name.length > 80) return fail(400, "invalid_name", "Enter a name (up to 80 characters).");
			return (await acct.renameServer(id, name)) ? ok({ ok: true }) : fail(404, "not_found", "No such server.");
		}
		if (server[3] === "revoke" && method === "POST") return (await acct.revokeServer(id)) ? ok({ ok: true }) : fail(404, "not_found", "No such server.");
	}

	if (pathname === "/v1/app/enroll-codes" && method === "POST") {
		if (!(await directory().hit(`code-create:${a.accountId}`, 20, HOUR))) return limited("codes");
		const code = newCode();
		const expires = Date.now() + CODE_TTL_MS;
		await directory().addCode(await sha256Hex(normCode(code)), a.accountId, expires);
		return ok({ code, expires_at: expires }, 201);
	}

	if (pathname === "/v1/app/enrollments" && method === "GET") return ok({ enrollments: await acct.pendingEnrollments() });

	const enr = /^\/v1\/app\/enrollments\/([0-9a-f]{8})\/(approve|reject)$/.exec(pathname);
	if (enr && method === "POST") {
		const approve = enr[2] === "approve";
		const name = approve ? str((await readJson(request)).name).trim().slice(0, 80) : "";
		const res = await acct.resolveEnrollment(enr[1]!, approve, name);
		if (!res) return fail(404, "not_found", "That request is gone or expired.");
		if ("server_id" in res) await directory().indexServer(res.server_id, a.accountId);
		return ok({ ok: true, ...res });
	}

	if (pathname === "/v1/app/token" && method === "POST") {
		const serverId = str((await readJson(request)).server_id);
		const s = await acct.getServer(serverId);
		if (!s || s.revoked_at) return fail(404, "not_found", "No such server.");
		const now = Math.floor(Date.now() / 1000);
		const token = await directory().sign({
			typ: "server_access",
			sub: a.accountId,
			device: a.sessionId,
			server: serverId,
			token_version: await acct.tokenVersion(),
			iat: now,
			exp: now + TOKEN_TTL_S,
			jti: randomToken(8),
		});
		return ok({ token, expires_at: (now + TOKEN_TTL_S) * 1000 });
	}
	return fail(404, "not_found", "No such route.");
}

/** Verifies a server credential without side effects. */
export async function authenticateServer(request: Request): Promise<{ accountId: string; serverId: string } | undefined> {
	const m = /^Bearer\s+(?:([0-9a-f-]{36})\.)?([0-9a-f]+)\.(\S+)$/i.exec(request.headers.get('authorization') ?? '');
	if (!m) return undefined;
	const accountId = m[1] ?? (await directory().lookupServer(m[2]!));
	if (!accountId) return undefined;
	const ok = await account(accountId).verifyServer(m[2]!, m[3]!);
	return ok ? { accountId, serverId: m[2]! } : undefined;
}

/** The relay binding a server holds, for /register and the migration checks. */
export async function serverRelayBinding(accountId: string, serverId: string): Promise<{ name: string; tokenHash: string } | undefined> {
	const row = await account(accountId).relayIdentity(serverId);
	if (!row || !row.relay_name) return undefined;
	return { name: row.relay_name, tokenHash: row.relay_token_hash };
}

export async function claimServerRelay(accountId: string, serverId: string, name: string, tokenHash: string): Promise<boolean> {
	if (!(await directory().claimRelayName(name, serverId))) return false;
	await account(accountId).bindRelay(serverId, name, tokenHash);
	return true;
}

export async function releaseServerRelay(accountId: string, serverId: string, name: string): Promise<void> {
	await directory().releaseRelayName(name, serverId);
	await account(accountId).unbindRelay(serverId);
}

export async function handleAccount(request: Request): Promise<Response | undefined> {
	const { pathname } = new URL(request.url);
	if (pathname === "/.well-known/console-keys" && request.method === "GET") {
		const res = ok(await directory().publicKeys());
		res.headers.set("cache-control", "public, max-age=300");
		return res;
	}
	if (!pathname.startsWith("/v1/")) return undefined;
	if (pathname === "/v1/keys" && request.method === "GET") return ok(await directory().publicKeys());

	if (request.method === "POST" && pathname === "/v1/auth/signup") return signup(request);
	if (request.method === "POST" && pathname === "/v1/auth/login") return login(request);

	if (request.method === "POST" && pathname === "/v1/enroll/request") return enrollRequest(request);
	if (request.method === "GET" && pathname === "/v1/enroll/status") return enrollStatus(request);
	if (request.method === "POST" && pathname === "/v1/enroll/code") return enrollRedeem(request);
	if (request.method === "POST" && pathname === "/v1/servers/heartbeat") return heartbeat(request);
	if (pathname.startsWith("/v1/app/")) return appRoutes(request, pathname);

	if (pathname === "/v1/auth/logout" || pathname === "/v1/me") {
		const a = await authed(request);
		if (!a) return fail(401, "unauthorized", "Sign in required.");
		if (pathname === "/v1/auth/logout" && request.method === "POST") {
			await account(a.accountId).revoke(a.sessionId);
			return ok({ ok: true });
		}
		if (pathname === "/v1/me" && request.method === "GET") return ok({ account: a.profile });
		if (pathname === "/v1/me" && request.method === "PATCH") {
			const name = str((await readJson(request)).display_name).trim();
			if (!name || name.length > 80) return fail(400, "invalid_display_name", "Enter a display name (up to 80 characters).");
			return ok({ account: await account(a.accountId).rename(name) });
		}
	}
	return fail(404, "not_found", "No such route.");
}
