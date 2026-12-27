import { checkCode, randomInt, randomToken, sha256Hex } from "../../crypto.ts";
import { fail, ok, readJson, str } from "../../http.ts";
import { REQUEST_TTL_MS } from "../account_do.ts";
import { account, directory } from "../stubs.ts";
import { clientIp, EMAIL_RE, HOUR, limited, MINUTE, normEmail } from "./shared.ts";

const CODE_ALPHABET = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const SECRET_HASH_RE = /^[0-9a-f]{64}$/;

const normCode = (s: string) => s.toUpperCase().replace(/[^A-Z0-9]/g, "");
const machineName = (v: unknown) => str(v).trim().slice(0, 80) || "Unnamed machine";
const machinePlatform = (v: unknown) => str(v).slice(0, 40);

/** A signed-in app asks for a code to type on a headless machine. */
export async function createCode(accountId: string): Promise<Response> {
	const dir = directory();
	if (!(await dir.hit(`code-create:${accountId}`, 20, HOUR))) return limited("codes");
	const raw = Array.from({ length: 8 }, () => CODE_ALPHABET[randomInt(CODE_ALPHABET.length)]).join(
		"",
	);
	const expires = Date.now() + REQUEST_TTL_MS;
	await dir.addCode(await sha256Hex(raw), accountId, expires);
	return ok({ code: `${raw.slice(0, 4)}-${raw.slice(4)}`, expires_at: expires }, 201);
}

/** The machine asks to join the account with this email. The reply is identical whether or not the email exists. */
export async function enrollRequest(request: Request): Promise<Response> {
	const b = await readJson(request);
	const email = normEmail(str(b.email));
	const secretHash = str(b.secret_hash);
	if (!EMAIL_RE.test(email) || !SECRET_HASH_RE.test(secretHash))
		return fail(400, "invalid_request", "Email and secret_hash are required.");
	const dir = directory();
	if (
		!(await dir.hit(`enroll-ip:${clientIp(request)}`, 10, HOUR)) ||
		!(await dir.hit(`enroll-email:${email}`, 5, HOUR))
	)
		return limited("requests");
	const accountId = await dir.lookupEmail(email);
	if (!accountId) {
		const token = `${crypto.randomUUID()}.${crypto.randomUUID().slice(0, 8)}.${randomToken(16)}`;
		const expires = Date.now() + REQUEST_TTL_MS;
		await dir.addDecoy(await sha256Hex(token), expires);
		return ok({ request: token, check_code: checkCode(), expires_at: expires });
	}
	const r = await account(accountId).requestEnrollment(
		machineName(b.machine_name),
		machinePlatform(b.platform),
		clientIp(request),
		secretHash,
	);
	return ok({
		request: `${accountId}.${r.id}.${r.secret}`,
		check_code: r.check_code,
		expires_at: r.expires_at,
	});
}

export async function enrollStatus(request: Request): Promise<Response> {
	const token = new URL(request.url).searchParams.get("request") ?? "";
	const [accountId, id, secret] = token.split(".");
	if (!accountId || !id || !secret) return fail(400, "invalid_request", "Missing request.");
	// Decoys first, so polling one never creates an Account object for a made-up id.
	const s =
		(await directory().decoyStatus(await sha256Hex(token))) ??
		(await account(accountId).enrollmentStatus(id, secret));
	return s ? ok({ ...s, account_id: accountId }) : fail(404, "not_found", "Unknown request.");
}

export async function enrollRedeem(request: Request): Promise<Response> {
	const b = await readJson(request);
	const secretHash = str(b.secret_hash);
	const code = normCode(str(b.code));
	if (code.length !== 8 || !SECRET_HASH_RE.test(secretHash))
		return fail(400, "invalid_request", "Code and secret_hash are required.");
	const dir = directory();
	if (!(await dir.hit(`redeem:${clientIp(request)}`, 10, 10 * MINUTE)))
		return limited("code attempts");
	const accountId = await dir.takeCode(await sha256Hex(code));
	if (!accountId) return fail(400, "invalid_code", "That code is wrong or expired.");
	const { serverId, email } = await account(accountId).enrollWithCode(
		machineName(b.machine_name),
		machinePlatform(b.platform),
		secretHash,
	);
	await dir.indexServer(serverId, accountId);
	return ok({ server_id: serverId, account_id: accountId, account: email }, 201);
}
