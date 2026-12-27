import { ok, readName } from "../../http.ts";
import { account } from "../stubs.ts";
import { invalidName, notFound } from "./shared.ts";

export async function listDevices(accountId: string, sessionId: string): Promise<Response> {
	return ok({ devices: await account(accountId).listDevices(sessionId) });
}

export async function revokeOtherDevices(accountId: string, sessionId: string): Promise<Response> {
	return ok({ ok: true, revoked: await account(accountId).revokeOtherDevices(sessionId) });
}

export async function deviceRoute(
	request: Request,
	accountId: string,
	deviceId: string,
	action: string,
): Promise<Response> {
	const acct = account(accountId);
	if (action === "rename") {
		const name = await readName(request);
		if (!name) return invalidName();
		return (await acct.renameDevice(deviceId, name)) ? ok({ ok: true }) : notFound("device");
	}
	return (await acct.revokeDevice(deviceId)) ? ok({ ok: true }) : notFound("device");
}
