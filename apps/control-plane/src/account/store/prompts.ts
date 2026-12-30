import { SkillStore } from "./skills.ts";

/** A prompt as a server holds it. `version` is the account version it was last in step with, 0 when new. */
export type LocalPrompt = {
	id: string; name: string; content: string; enabled: number; version: number; created_at: number; updated_at: number;
};

type PromptRow = LocalPrompt & { updated_by: string; deleted_at: number | null };

/** The account's global prompts. Every server keeps its own copy in step with these. */
export class PromptStore extends SkillStore {
	private prompt(id: string): PromptRow | undefined {
		return this.sql.exec<PromptRow>("SELECT * FROM prompts WHERE id = ?", id).toArray()[0];
	}

	private promptNamed(name: string, exceptId: string): PromptRow | undefined {
		return this.sql.exec<PromptRow>(
			"SELECT * FROM prompts WHERE deleted_at IS NULL AND id != ? AND name = ? COLLATE NOCASE", exceptId, name).toArray()[0];
	}

	syncPrompts(serverId: string, local: LocalPrompt[], deleted: Record<string, number>, applied: Record<string, number>) {
		const now = Date.now();
		const from = this.serverName(serverId);
		const merged: string[] = [];
		let changed = false;

		for (const [id, version] of Object.entries(deleted)) {
			// A delete of an older version loses: someone has edited the prompt since.
			const r = this.sql.exec(
				"UPDATE prompts SET content = '', version = version + 1, deleted_at = ?, updated_by = ? WHERE id = ? AND version = ? AND deleted_at IS NULL",
				now, serverId, id, version);
			if (r.rowsWritten) changed = true;
		}

		const accepted = local.filter((l) => {
			const row = this.prompt(l.id);
			if (!row) return true;
			if (row.deleted_at) return l.updated_at > row.deleted_at;
			if (row.name === l.name && row.content === l.content && row.enabled === l.enabled) return false;
			return l.version === row.version || l.updated_at > row.updated_at;
		});
		// Names are freed first so prompts in one upload can trade them.
		for (const l of accepted) this.sql.exec("UPDATE prompts SET name = id WHERE id = ?", l.id);
		for (const l of accepted) {
			const row = this.prompt(l.id);
			if (!row || row.deleted_at) {
				if (this.promptNamed(l.name, l.id)?.content === l.content) {
					merged.push(l.id);
					continue;
				}
			}
			let name = l.name;
			for (let n = 1; this.promptNamed(name, l.id); n++) name = `${l.name} (${from}${n > 1 ? ` ${n}` : ""})`;
			this.sql.exec(
				`INSERT INTO prompts (id, name, content, enabled, version, created_at, updated_at, updated_by) VALUES (?, ?, ?, ?, 1, ?, ?, ?)
				 ON CONFLICT(id) DO UPDATE SET name = excluded.name, content = excluded.content, enabled = excluded.enabled,
				 version = version + 1, updated_at = excluded.updated_at, updated_by = excluded.updated_by, deleted_at = NULL`,
				l.id, name, l.content, l.enabled, l.created_at, l.updated_at, serverId,
			);
			changed = true;
		}

		let revision = this.ctx.storage.kv.get<number>("prompts_revision") ?? 0;
		if (changed) this.ctx.storage.kv.put("prompts_revision", ++revision);
		this.sql.exec(
			"INSERT INTO prompt_servers (server_id, applied, synced_at) VALUES (?, ?, ?) ON CONFLICT(server_id) DO UPDATE SET applied = excluded.applied, synced_at = excluded.synced_at",
			serverId, JSON.stringify(applied), now,
		);

		const rows = this.sql.exec<PromptRow>("SELECT * FROM prompts").toArray();
		const held = new Set([...Object.keys(applied), ...local.map((l) => l.id)]);
		return {
			revision,
			prompts: rows.filter((r) => !r.deleted_at && applied[r.id] !== r.version).map((r) => ({
				id: r.id, name: r.name, content: r.content, enabled: !!r.enabled, version: r.version,
				created_at: r.created_at, updated_at: r.updated_at,
			})),
			removed: [...merged, ...rows.filter((r) => r.deleted_at && held.has(r.id) && !merged.includes(r.id)).map((r) => r.id)],
		};
	}

	listPrompts() {
		const servers = this.listServers();
		const applied = new Map(this.sql.exec<{ server_id: string; applied: string }>("SELECT server_id, applied FROM prompt_servers").toArray()
			.map((s) => [s.server_id, JSON.parse(s.applied) as Record<string, number>]));
		const rows = this.sql.exec<PromptRow & { by: string }>(
			"SELECT p.*, COALESCE(v.name, '') AS by FROM prompts p LEFT JOIN servers v ON v.id = p.updated_by WHERE p.deleted_at IS NULL ORDER BY p.created_at, p.name").toArray();
		return {
			prompts: rows.map((r) => {
				const holders = servers.filter((s) => applied.get(s.id)?.[r.id] === r.version).map((s) => s.name);
				return {
					key: r.id, name: r.name, content: r.content, enabled: !!r.enabled, version: r.version,
					updated_at: r.updated_at, updated_by: r.by, servers_synced: holders.length, servers: holders,
				};
			}),
			servers_total: servers.length,
		};
	}
}
