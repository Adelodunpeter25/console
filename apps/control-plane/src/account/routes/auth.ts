import { fail, ok, readJson, readName, str } from "../../http.ts";
import { authed, signInRequired } from "../session.ts";
import { account, directory } from "../stubs.ts";
import { clientIp, EMAIL_RE, HOUR, limited, normEmail } from "./shared.ts";

const invalidDisplayName = () =>
	fail(400, "invalid_display_name", "Enter a display name (up to 80 characters).");

export async function signup(request: Request): Promise<Response> {
	if (!(await directory().hit(`signup:${clientIp(request)}`, 10, HOUR))) return limited("sign-ups");
	const b = await readJson(request);
	const email = normEmail(str(b.email));
	const password = str(b.password);
	const name = str(b.display_name).trim();
	if (!EMAIL_RE.test(email) || email.length > 254)
		return fail(400, "invalid_email", "Enter a valid email address.");
	if (password.length < 8 || password.length > 256)
		return fail(400, "invalid_password", "Password must be 8 to 256 characters.");
	if (!name || name.length > 80) return invalidDisplayName();

	const id = crypto.randomUUID();
	const dir = directory();
	if (!(await dir.claimEmail(email, id)))
		return fail(409, "email_taken", "An account with this email already exists.");
	try {
		return ok({ account: await account(id).create(id, email, password, name) }, 201);
	} catch (e) {
		await dir.releaseEmail(email, id);
		throw e;
	}
}

export async function login(request: Request): Promise<Response> {
	const b = await readJson(request);
	const found = await directory().lookupLogin(clientIp(request), normEmail(str(b.email)));
	if (found.limited) return limited("sign-in attempts");
	const session = found.accountId
		? await account(found.accountId).login(str(b.password), {
				userAgent: request.headers.get("user-agent") ?? "",
				name: str(b.device_name),
				platform: str(b.platform),
				knownId: str(b.device_id),
			})
		: null;
	return session ? ok(session) : fail(401, "invalid_credentials", "Email or password is incorrect.");
}

export async function logout(request: Request): Promise<Response> {
	const a = await authed(request);
	if (!a) return signInRequired();
	await account(a.accountId).revoke(a.sessionId);
	return ok({ ok: true });
}

export async function me(request: Request): Promise<Response> {
	const a = await authed(request);
	if (!a) return signInRequired();
	if (request.method === "DELETE") {
		if (!(await directory().hit(`erase:${a.accountId}`, 10, HOUR))) return limited("attempts");
		if (!(await account(a.accountId).erase(str((await readJson(request)).password))))
			return fail(401, "invalid_credentials", "Password is incorrect.");
		await directory().forget(a.accountId);
		return ok({ ok: true });
	}
	if (request.method === "GET") return ok({ account: a.profile });
	const name = await readName(request, "display_name");
	return name ? ok({ account: await account(a.accountId).rename(name) }) : invalidDisplayName();
}
