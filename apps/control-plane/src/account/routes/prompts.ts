import { ok, readJson, str } from "../../http.ts";
import { authenticateServer, serverCredentialsRequired } from "../server_auth.ts";
import { account } from "../stubs.ts";

const MAX_BYTES = 64 * 1024;

const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : 0);

function versions(v: unknown): Record<string, number> {
	return v && typeof v === "object" ? Object.fromEntries(Object.entries(v).map(([id, version]) => [id, num(version)])) : {};
}

/** A server uploads the global prompts it changed or deleted and gets back what to apply. */
export async function syncPrompts(request: Request): Promise<Response> {
	const server = await authenticateServer(request);
	if (!server) return serverCredentialsRequired();
	const b = await readJson(request);
	const now = Date.now();
	// Edits from different machines are compared by time, so put them all on this clock.
	const skew = num(b.now) ? now - num(b.now) : 0;
	const at = (v: unknown) => Math.min(num(v) + skew, now);
	const local = (Array.isArray(b.local) ? b.local : []).slice(0, 1000).map((l: Record<string, unknown>) => ({
		id: str(l.id), name: str(l.name), content: str(l.content), enabled: l.enabled === true ? 1 : 0,
		version: num(l.version), created_at: at(l.created_at), updated_at: at(l.updated_at),
	})).filter((l) => /^[\w-]{1,80}$/.test(l.id) && l.name && l.content && l.name.length + l.content.length <= MAX_BYTES);
	return ok(await account(server.accountId).syncPrompts(server.serverId, local, versions(b.deleted), versions(b.applied)));
}

export async function listPrompts(accountId: string): Promise<Response> {
	return ok(await account(accountId).listPrompts());
}
