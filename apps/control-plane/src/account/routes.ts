import { env } from "cloudflare:workers";
import { fail, ok, readJson, str } from "../http.ts";
import type { Account, Profile } from "./account_do.ts";
import type { Directory } from "./directory.ts";

var directories = env.DIRECTORY as DurableObjectNamespace<Directory>;
var accounts = env.ACCOUNT as DurableObjectNamespace<Account>;
var directory = () => directories.get(directories.idFromName("global"));
var account = (id: string) => accounts.get(accounts.idFromName(id));

var EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
var normEmail = (s: string) => s.trim().toLowerCase();

async function signup(request: Request): Promise<Response> {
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
	const id = await directory().lookupEmail(normEmail(str(b.email)));
	const session = id ? await account(id).login(str(b.password), request.headers.get("user-agent") ?? "") : null;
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
