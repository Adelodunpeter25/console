import { sha256Hex } from "../../crypto.ts";
import { notFound } from "./shared.ts";
import { account, directory } from "../stubs.ts";

/** Serves one shared artifact snapshot. Public: the token is the credential. */
export async function serveShare(token: string): Promise<Response> {
	const hash = await sha256Hex(token);
	const accountId = await directory().lookupShare(hash);
	if (!accountId) return notFound("share");
	const s = await account(accountId).readShare(hash);
	if (!s) return notFound("share");
	return new Response(s.content, {
		headers: {
			"Content-Type": s.content_type,
			"X-Content-Type-Options": "nosniff",
			"Cache-Control": "no-store",
		},
	});
}
