import { env } from "cloudflare:workers";
import { fail, ok, readJson, str } from "../../http.ts";
import { sendFcm, type FcmConfig } from "../fcm.ts";
import { authenticateServer, serverCredentialsRequired } from "../server_auth.ts";
import { account } from "../stubs.ts";
import { notFound } from "./shared.ts";

export async function setPushToken(
	request: Request,
	accountId: string,
	sessionId: string,
): Promise<Response> {
	const token = str((await readJson(request)).token);
	if (!token || token.length > 512) return fail(400, "invalid_token", "Enter a push token.");
	await account(accountId).setPushToken(sessionId, token);
	return ok({ ok: true });
}

/** A server hands over a box only the phone can open. */
export async function sendPush(request: Request): Promise<Response> {
	const server = await authenticateServer(request);
	if (!server) return serverCredentialsRequired();
	const b = await readJson(request);
	const box = str(b.box);
	if (!box || box.length > 3500) return fail(400, "invalid_box", "Missing or oversized payload.");
	const acct = account(server.accountId);
	const token = await acct.pushToken(str(b.device_id));
	if (!token) return notFound("device");
	const sent = await sendFcm(env as unknown as FcmConfig, token, { box }, b.silent === true);
	if (sent === "gone") await acct.clearPushToken(token);
	return sent === "failed" ? fail(502, "push_failed", "Could not deliver.") : ok({ ok: true });
}
