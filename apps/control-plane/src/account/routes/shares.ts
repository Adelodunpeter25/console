import { sha256Hex } from "../../crypto.ts";
import { notFound } from "./shared.ts";
import { markdownSharePage } from "./markdown_share.ts";
import { account, directory } from "../stubs.ts";

/** Serves one shared artifact snapshot. Public: the token is the credential. */
export async function serveShare(token: string): Promise<Response> {
	const hash = await sha256Hex(token);
	const accountId = await directory().lookupShare(hash);
	if (!accountId) return notFound("share");
	const s = await account(accountId).readShare(hash);
	if (!s) return notFound("share");
	// Markdown snapshots render as a document; browsers cannot render
	// markdown directly.
	const [contentType, body] =
		s.kind === "markdown"
			? ["text/html; charset=utf-8", markdownSharePage(s.title, new TextDecoder().decode(s.content))]
			: [s.content_type, s.content];
	return new Response(body, {
		headers: {
			"Content-Type": contentType,
			"X-Content-Type-Options": "nosniff",
			"Cache-Control": "no-store",
		},
	});
}
