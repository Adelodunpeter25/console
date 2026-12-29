import { ServerStore } from "./servers.ts";

/** Shared artifacts: snapshots a server published for a public, unguessable URL. */
export class ShareStore extends ServerStore {
	upsertShare(
		tokenHash: string,
		slug: string,
		title: string,
		kind: string,
		contentType: string,
		content: Uint8Array,
	): void {
		const now = Date.now();
		// sqlite stores ArrayBuffer, not a view over one.
		const blob = content.buffer.slice(
			content.byteOffset,
			content.byteOffset + content.byteLength,
		) as ArrayBuffer;
		this.sql.exec(
			`INSERT INTO shares (token_hash, slug, title, kind, content_type, content, created_at, updated_at)
			 VALUES (?, ?, ?, ?, ?, ?, ?, ?)
			 ON CONFLICT (token_hash) DO UPDATE SET slug = ?, title = ?, kind = ?, content_type = ?, content = ?, updated_at = ?`,
			tokenHash,
			slug,
			title,
			kind,
			contentType,
			blob,
			now,
			now,
			slug,
			title,
			kind,
			contentType,
			blob,
			now,
		);
	}

	deleteShare(tokenHash: string): boolean {
		return this.sql.exec("DELETE FROM shares WHERE token_hash = ?", tokenHash).rowsWritten > 0;
	}

	readShare(
		tokenHash: string,
	): { slug: string; title: string; kind: string; content_type: string; content: ArrayBuffer } | null {
		return (
			this.sql
				.exec<{ slug: string; title: string; kind: string; content_type: string; content: ArrayBuffer }>(
					"SELECT slug, title, kind, content_type, content FROM shares WHERE token_hash = ?",
					tokenHash,
				)
				.toArray()[0] ?? null
		);
	}
}
