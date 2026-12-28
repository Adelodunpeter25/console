import { ServerStore } from "./servers.ts";

const MAX_BYTES = 64 * 1024;
const MAX_SKILLS = 300;
const UNDO_MS = 30 * 24 * 3600 * 1000;

export const skillKey = (name: string) => name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 64);

export type LocalSkill = { name: string; content: string; checksum: string; base_version: number; mtime: number };

type SkillRow = {
	name_key: string; name: string; description: string; content: string; checksum: string;
	version: number; updated_at: number; updated_by: string; deleted_at: number | null;
};

/** What the apps show once servers have joined with skills of their own. */
type ImportSummary = { added: string[]; conflicts: { name: string; from: string; servers: number }[] };

function describe(content: string): string {
	const front = /^---\r?\n([\s\S]*?)\r?\n---/.exec(content)?.[1] ?? "";
	return /^description:\s*(.+)$/m.exec(front)?.[1]?.trim().replace(/^["']|["']$/g, "").slice(0, 300) ?? "";
}

/** The account's personal skills. A server uploads what it finds on disk and mirrors what comes back. */
export class SkillStore extends ServerStore {
	private bump(): number {
		const revision = (this.ctx.storage.kv.get<number>("skills_revision") ?? 0) + 1;
		this.ctx.storage.kv.put("skills_revision", revision);
		return revision;
	}

	private serverName(id: string): string {
		return this.sql.exec<{ name: string }>("SELECT name FROM servers WHERE id = ?", id).toArray()[0]?.name ?? "a server";
	}

	syncSkills(serverId: string, firstSync: boolean, local: LocalSkill[], applied: Record<string, number>) {
		const now = Date.now();
		this.sql.exec("DELETE FROM skills WHERE deleted_at IS NOT NULL AND deleted_at < ?", now - UNDO_MS);
		const summary = this.ctx.storage.kv.get<ImportSummary>("skills_import") ?? { added: [], conflicts: [] };
		const from = this.serverName(serverId);
		let changed = false;

		for (const l of local.slice(0, MAX_SKILLS)) {
			const key = skillKey(l.name);
			if (!key || !l.content.trim() || l.content.length > MAX_BYTES) continue;
			const row = this.sql.exec<SkillRow>("SELECT * FROM skills WHERE name_key = ?", key).toArray()[0];
			const write = (version: number) => {
				this.sql.exec(
					`INSERT INTO skills (name_key, name, description, content, checksum, version, updated_at, updated_by, deleted_at)
					 VALUES (?, ?, ?, ?, ?, ?, ?, ?, NULL)
					 ON CONFLICT(name_key) DO UPDATE SET name = excluded.name, description = excluded.description, content = excluded.content,
					 checksum = excluded.checksum, version = excluded.version, updated_at = excluded.updated_at, updated_by = excluded.updated_by, deleted_at = NULL`,
					key, l.name.slice(0, 80), describe(l.content), l.content, l.checksum, version, l.mtime > 0 ? Math.min(l.mtime, now) : now, serverId,
				);
				changed = true;
			};
			if (!row) {
				write(1);
				if (firstSync) summary.added.push(key);
			} else if (row.deleted_at) {
				// Deleted in an app: only a file touched since then brings it back.
				if (l.mtime > row.deleted_at) write(row.version + 1);
			} else if (row.checksum !== l.checksum) {
				// An edit made on top of the latest version wins; otherwise the newer file does.
				const accept = l.base_version === row.version || l.mtime > row.updated_at;
				if (accept) write(row.version + 1);
				if (firstSync) {
					const kept = accept ? from : this.serverName(row.updated_by);
					const seen = summary.conflicts.find((c) => c.name === key);
					if (seen) { seen.servers += 1; seen.from = kept; } else summary.conflicts.push({ name: key, from: kept, servers: 2 });
				}
			}
		}

		const revision = changed ? this.bump() : (this.ctx.storage.kv.get<number>("skills_revision") ?? 0);
		if (firstSync && (summary.added.length || summary.conflicts.length)) this.ctx.storage.kv.put("skills_import", summary);

		const rows = this.sql.exec<SkillRow>("SELECT * FROM skills WHERE deleted_at IS NULL").toArray();
		const live = Object.fromEntries(rows.map((r) => [r.name_key, r.version]));
		this.sql.exec(
			"INSERT INTO skill_servers (server_id, applied, synced_at) VALUES (?, ?, ?) ON CONFLICT(server_id) DO UPDATE SET applied = excluded.applied, synced_at = excluded.synced_at",
			serverId, JSON.stringify(live), now,
		);
		return {
			revision,
			skills: rows.filter((r) => applied[r.name_key] !== r.version).map((r) => ({ key: r.name_key, name: r.name, content: r.content, version: r.version })),
			removed: Object.keys(applied).filter((k) => !(k in live)),
		};
	}

	listSkills() {
		const servers = this.sql.exec<{ id: string }>("SELECT id FROM servers WHERE revoked_at IS NULL").toArray().map((s) => s.id);
		const applied = this.sql.exec<{ server_id: string; applied: string }>("SELECT server_id, applied FROM skill_servers").toArray()
			.filter((s) => servers.includes(s.server_id)).map((s) => JSON.parse(s.applied) as Record<string, number>);
		const rows = this.sql.exec<SkillRow & { by: string }>(
			"SELECT s.*, COALESCE(v.name, '') AS by FROM skills s LEFT JOIN servers v ON v.id = s.updated_by ORDER BY s.name_key").toArray();
		const view = (r: SkillRow & { by: string }) => ({
			key: r.name_key, name: r.name, description: r.description, content: r.content, version: r.version,
			updated_at: r.updated_at, updated_by: r.by, servers_synced: applied.filter((a) => a[r.name_key] === r.version).length,
		});
		return {
			skills: rows.filter((r) => !r.deleted_at).map(view),
			deleted: rows.filter((r) => r.deleted_at).map((r) => ({ key: r.name_key, name: r.name, deleted_at: r.deleted_at })),
			servers_total: servers.length,
			import: this.ctx.storage.kv.get<ImportSummary>("skills_import") ?? null,
		};
	}

	deleteSkill(key: string): boolean {
		const r = this.sql.exec("UPDATE skills SET deleted_at = ? WHERE name_key = ? AND deleted_at IS NULL", Date.now(), key);
		if (r.rowsWritten === 0) return false;
		this.bump();
		return true;
	}

	restoreSkill(key: string): boolean {
		const r = this.sql.exec("UPDATE skills SET deleted_at = NULL, version = version + 1, updated_at = ? WHERE name_key = ? AND deleted_at IS NOT NULL", Date.now(), key);
		if (r.rowsWritten === 0) return false;
		this.bump();
		return true;
	}

	dismissSkillImport(): void {
		this.ctx.storage.kv.delete("skills_import");
	}
}
