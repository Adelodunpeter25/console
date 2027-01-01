import { decodeBase64, randomToken, sha256Hex } from "../../crypto.ts";
import { fail, ok, readJson, readName, str } from "../../http.ts";
import { serverCredentialsRequired, serverToken, authenticateServer } from "../server_auth.ts";
import { sessionToken, signInRequired } from "../session.ts";
import { account, directory } from "../stubs.ts";
import { sign } from "../token.ts";
import { invalidName, notFound } from "./shared.ts";

const TOKEN_TTL_S = 15 * 60;
const NODE_ID_RE = /^[0-9a-f]{64}$/;

/** What a client connects to: iroh when the server has a node id, its public address otherwise. */
function addresses(s: { node_id: string; public_url: string }) {
	const iroh = NODE_ID_RE.test(s.node_id) ? `console-iroh://${s.node_id}` : "";
	return { base_url: iroh || s.public_url, iroh_url: iroh, relay_url: s.public_url };
}

export async function heartbeat(request: Request): Promise<Response> {
	const token = await serverToken(request);
	if (!token) return serverCredentialsRequired();
	const b = await readJson(request);
	const r = await account(token.accountId).heartbeat(token.serverId, token.secret, {
		name: str(b.name),
		node_id: str(b.node_id).slice(0, 200),
		public_url: str(b.public_url).slice(0, 500),
		version: str(b.version).slice(0, 40),
		share_internet: b.share_internet === true,
		remote_work: b.remote_work === true,
	});
	if (!r) return serverCredentialsRequired();
	return ok({ ...r.reply, account_id: token.accountId });
}

/** Checks the session itself, in the same Account call that looks up the server. */
export async function serverAccessToken(request: Request): Promise<Response> {
	const session = sessionToken(request);
	if (!session) return signInRequired();
	const serverId = str((await readJson(request)).server_id);
	const grant = await account(session.accountId).authorizeToken(
		session.sessionId,
		session.secret,
		serverId,
	);
	if ("error" in grant)
		return grant.error === "unauthorized" ? signInRequired() : notFound("server");
	const now = Math.floor(Date.now() / 1000);
	const token = await sign({
		typ: "server_access",
		sub: session.accountId,
		device: session.sessionId,
		server: serverId,
		token_version: grant.tokenVersion,
		iat: now,
		exp: now + TOKEN_TTL_S,
		jti: randomToken(8),
	});
	return ok({ token, expires_at: (now + TOKEN_TTL_S) * 1000 });
}

/** Publishes an artifact snapshot for a public, unguessable URL. A re-share
 * with the same token replaces the snapshot; the URL never changes. */
export async function shareArtifact(request: Request): Promise<Response> {
	const auth = await authenticateServer(request);
	if (!auth) return serverCredentialsRequired();
	const b = await readJson(request);
	const slug = str(b.slug);
	const title = str(b.title);
	const kind = str(b.kind);
	const token = str(b.token);
	if (!/^[a-z0-9][a-z0-9-]*$/.test(slug)) return fail(400, "invalid_name", "Bad slug.");
	if (kind !== "html" && kind !== "markdown") return fail(400, "invalid_name", "Bad kind.");
	if (token && !/^[0-9a-f]{32}$/.test(token)) return fail(400, "invalid_name", "Bad token.");
	const contentType = kind === "html" ? "text/html; charset=utf-8" : "text/plain; charset=utf-8";
	const content = decodeBase64(str(b.content));
	if (!content || content.length === 0) return fail(400, "invalid_name", "Empty content.");
	if (content.length > SHARE_MAX_BYTES)
		return fail(413, "too_large", "Artifact too large to share.");
	// A re-share passes its existing token so the URL stays stable.
	const newToken = token || randomToken(16);
	const hash = await sha256Hex(newToken);
	await account(auth.accountId).upsertShare(hash, slug, title, kind, contentType, content);
	await directory().claimShare(hash, auth.accountId);
	return ok({ token: newToken, url: `${new URL(request.url).origin}/s/${newToken}` });
}

const SHARE_MAX_BYTES = 512 * 1024;

/** Revokes one of this server's shared artifacts. */
export async function unshareArtifact(request: Request): Promise<Response> {
	const auth = await authenticateServer(request);
	if (!auth) return serverCredentialsRequired();
	const token = str((await readJson(request)).token);
	if (!/^[0-9a-f]{32}$/.test(token)) return fail(400, "invalid_name", "Bad token.");
	const hash = await sha256Hex(token);
	const gone = account(auth.accountId).deleteShare(hash);
	await directory().releaseShare(hash, auth.accountId);
	return ok({ deleted: await gone });
}

export async function overview(accountId: string, sessionId: string): Promise<Response> {
	const o = await account(accountId).overview(sessionId);
	return ok({ ...o, servers: o.servers.map((s) => ({ ...s, ...addresses(s) })) });
}

export async function listServers(accountId: string): Promise<Response> {
	const servers = await account(accountId).listServers();
	return ok({ servers: servers.map((s) => ({ ...s, ...addresses(s) })) });
}

/** Startup only: id and addresses, no display fields. Lets a warm start
 * mint server tokens without paying for the full list. */
export async function listServerAddresses(
	accountId: string,
	sessionId: string,
	withTokens: boolean,
): Promise<Response> {
	if (!withTokens) {
		const servers = await account(accountId).listServerAddresses();
		return ok({ servers: servers.map((s) => ({ id: s.id, ...addresses(s) })) });
	}
	// ?tokens=1 saves a cold start one /v1/app/token round trip per server.
	const { servers, tokenVersion } = await account(accountId).serverAddressGrants();
	const now = Math.floor(Date.now() / 1000);
	const expiresAt = (now + TOKEN_TTL_S) * 1000;
	const signed = await Promise.all(
		servers.map(async (s) => ({
			id: s.id,
			...addresses(s),
			token: await sign({
				typ: "server_access",
				sub: accountId,
				device: sessionId,
				server: s.id,
				token_version: tokenVersion,
				iat: now,
				exp: now + TOKEN_TTL_S,
				jti: randomToken(8),
			}),
			token_expires_at: expiresAt,
		})),
	);
	return ok({ servers: signed });
}

export async function serverRoute(
	request: Request,
	accountId: string,
	id: string,
	action: string | undefined,
): Promise<Response | undefined> {
	const acct = account(accountId);
	if (!action && request.method === "GET") {
		const s = await acct.getServer(id);
		return s ? ok({ server: { ...s, ...addresses(s) } }) : notFound("server");
	}
	if (action === "rename" && request.method === "POST") {
		const name = await readName(request);
		if (!name) return invalidName();
		return (await acct.renameServer(id, name)) ? ok({ ok: true }) : notFound("server");
	}
	if (action === "revoke" && request.method === "POST") {
		if (!(await acct.revokeServer(id))) return notFound("server");
		return ok({ ok: true });
	}
	return undefined;
}

export async function enrollments(
	request: Request,
	accountId: string,
	id?: string,
	action?: string,
): Promise<Response | undefined> {
	const acct = account(accountId);
	if (!id)
		return request.method === "GET"
			? ok({ enrollments: await acct.pendingEnrollments() })
			: undefined;
	if (request.method !== "POST") return undefined;
	const approve = action === "approve";
	const name = approve
		? str((await readJson(request)).name)
				.trim()
				.slice(0, 80)
		: "";
	const res = await acct.resolveEnrollment(id, approve, name);
	if (!res) return fail(404, "not_found", "That request is gone or expired.");
	if ("server_id" in res) await directory().indexServer(res.server_id, accountId);
	return ok({ ok: true, ...res });
}
