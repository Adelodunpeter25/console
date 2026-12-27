import { bearer, fail } from "../http.ts";
import { account, directory } from "./stubs.ts";

export const serverCredentialsRequired = () =>
	fail(401, "unauthorized", "Server credentials required.");

/** Splits a bearer "<accountId>.<serverId>.<secret>" without checking the secret.
 * The older "<serverId>.<secret>" needs one extra lookup for the account. */
export async function serverToken(request: Request) {
	const m = /^(?:([0-9a-f-]{36})\.)?([0-9a-f]+)\.(\S+)$/i.exec(bearer(request));
	if (!m) return undefined;
	const accountId = m[1] ?? (await directory().lookupServer(m[2]!));
	return accountId ? { accountId, serverId: m[2]!, secret: m[3]! } : undefined;
}

/** Verifies a server credential without side effects. */
export async function authenticateServer(request: Request) {
	const token = await serverToken(request);
	if (!token) return undefined;
	const server = await account(token.accountId).verifyServer(token.serverId, token.secret);
	return server
		? { accountId: token.accountId, serverId: token.serverId, relayName: server.relayName }
		: undefined;
}
