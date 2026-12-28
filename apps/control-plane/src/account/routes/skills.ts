import { ok, readJson, str } from "../../http.ts";
import { authenticateServer, serverCredentialsRequired } from "../server_auth.ts";
import { account } from "../stubs.ts";
import { notFound } from "./shared.ts";

/** A server uploads the skills it changed and gets back what to mirror. */
export async function syncSkills(request: Request): Promise<Response> {
	const server = await authenticateServer(request);
	if (!server) return serverCredentialsRequired();
	const b = await readJson(request);
	const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : 0);
	const local = (Array.isArray(b.local) ? b.local : []).slice(0, 300).map((l: Record<string, unknown>) => ({
		name: str(l.name), content: str(l.content), checksum: str(l.checksum).slice(0, 80), base_version: num(l.base_version), mtime: num(l.mtime),
	}));
	const applied: Record<string, number> = {};
	if (b.applied && typeof b.applied === "object") for (const [k, v] of Object.entries(b.applied)) applied[k] = num(v);
	return ok(await account(server.accountId).syncSkills(server.serverId, b.first_sync === true, local, applied));
}

export async function listSkills(accountId: string): Promise<Response> {
	return ok(await account(accountId).listSkills());
}

export async function skillRoute(accountId: string, key: string, action: string): Promise<Response> {
	const acct = account(accountId);
	const done = action === "delete" ? await acct.deleteSkill(key) : await acct.restoreSkill(key);
	return done ? ok({ ok: true }) : notFound("skill");
}

export async function dismissSkillImport(accountId: string): Promise<Response> {
	await account(accountId).dismissSkillImport();
	return ok({ ok: true });
}
