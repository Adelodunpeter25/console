import { bearer, fail } from "../http.ts";
import type { Profile } from "./store/sessions.ts";
import { account } from "./stubs.ts";

export const signInRequired = () => fail(401, "unauthorized", "Sign in required.");

/** Splits a bearer "<accountId>.<sessionId>.<secret>" without checking it. */
export function sessionToken(request: Request) {
	const [accountId, sessionId, secret] = bearer(request).split(".");
	return accountId && sessionId && secret ? { accountId, sessionId, secret } : undefined;
}

export async function authed(
	request: Request,
): Promise<{ profile: Profile; accountId: string; sessionId: string } | undefined> {
	const token = sessionToken(request);
	if (!token) return undefined;
	const profile = await account(token.accountId).authenticate(token.sessionId, token.secret);
	return profile ? { profile, accountId: token.accountId, sessionId: token.sessionId } : undefined;
}
