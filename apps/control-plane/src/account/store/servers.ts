import { sha256Hex } from "../../crypto.ts";
import { SessionStore } from "./sessions.ts";

const SERVER_COLS =
	"id, name, platform, version, node_id, public_url, created_at, last_heartbeat_at, revoked_at";
const HEARTBEAT_WRITE_MS = 10 * 60 * 1000;

export type ServerRow = {
	id: string;
	name: string;
	platform: string;
	version: string;
	node_id: string;
	public_url: string;
	created_at: number;
	last_heartbeat_at: number | null;
	revoked_at: number | null;
};

export type HeartbeatInfo = {
	name: string;
	node_id: string;
	public_url: string;
	version: string;
	share_internet: boolean;
	/** The server lets the account's other servers run work on it. */
	remote_work: boolean;
};

export class ServerStore extends SessionStore {
	createServer(name: string, platform: string, secretHash: string): string {
		const id = crypto.randomUUID().replaceAll("-", "").slice(0, 12);
		this.sql.exec(
			"INSERT INTO servers (id, name, secret_hash, platform, created_at) VALUES (?, ?, ?, ?, ?)",
			id,
			name,
			secretHash,
			platform,
			Date.now(),
		);
		return id;
	}

	enrollWithCode(name: string, platform: string, secretHash: string) {
		return {
			serverId: this.createServer(name, platform, secretHash),
			email: this.profile()?.email,
		};
	}

	listServers(): ServerRow[] {
		return this.sql
			.exec<ServerRow>(
				`SELECT ${SERVER_COLS} FROM servers WHERE revoked_at IS NULL ORDER BY created_at`,
			)
			.toArray();
	}

	/** Startup only: id plus addresses, so the app can mint tokens at once. */
	listServerAddresses() {
		return this.sql
			.exec<{ id: string; node_id: string; public_url: string }>(
				"SELECT id, node_id, public_url FROM servers WHERE revoked_at IS NULL ORDER BY created_at",
			)
			.toArray();
	}

	/** The startup list plus what a token for each needs, in one call. */
	serverAddressGrants() {
		return { servers: this.listServerAddresses(), tokenVersion: this.tokenVersion() };
	}

	getServer(id: string): ServerRow | undefined {
		return this.sql
			.exec<ServerRow>(`SELECT ${SERVER_COLS} FROM servers WHERE id = ?`, id)
			.toArray()[0];
	}

	renameServer(id: string, name: string): boolean {
		return (
			this.sql.exec("UPDATE servers SET name = ? WHERE id = ? AND revoked_at IS NULL", name, id)
				.rowsWritten > 0
		);
	}

	/** Marks the server revoked and bumps token_version so tokens already issued stop being accepted.
	 * Returns false if there was nothing to revoke. */
	revokeServer(id: string): boolean {
		const r = this.sql.exec(
			"UPDATE servers SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL",
			Date.now(),
			id,
		);
		if (r.rowsWritten === 0) return false;
		this.sql.exec("UPDATE accounts SET token_version = token_version + 1");
		return true;
	}

	private tokenVersion(): number {
		return (
			this.sql
				.exec<{ token_version: number }>("SELECT token_version FROM accounts LIMIT 1")
				.toArray()[0]?.token_version ?? 1
		);
	}

	/** Everything minting a server token needs, in one call. */
	async authorizeToken(sessionId: string, secret: string, serverId: string) {
		const profile = await this.authenticate(sessionId, secret);
		if (!profile) return { error: "unauthorized" as const };
		const server = this.getServer(serverId);
		if (!server || server.revoked_at) return { error: "not_found" as const };
		return { accountId: profile.id, tokenVersion: this.tokenVersion() };
	}

	/** Checks a server secret without touching heartbeat state. */
	async verifyServer(id: string, secret: string): Promise<boolean> {
		const hash = await sha256Hex(secret);
		const row = this.sql
			.exec<{ secret_hash: string; revoked_at: number | null }>(
				"SELECT secret_hash, revoked_at FROM servers WHERE id = ?",
				id,
			)
			.toArray()[0];
		return !!row && !row.revoked_at && row.secret_hash === hash;
	}

	async heartbeat(id: string, secret: string, info: HeartbeatInfo) {
		const hash = await sha256Hex(secret);
		const row = this.sql
			.exec<{
				secret_hash: string;
				revoked_at: number | null;
				name: string;
				last_heartbeat_at: number | null;
				node_id: string;
				public_url: string;
				version: string;
				share_internet: number;
				remote_work: number;
			}>(
				"SELECT secret_hash, revoked_at, name, last_heartbeat_at, node_id, public_url, version, share_internet, remote_work FROM servers WHERE id = ?",
				id,
			)
			.toArray()[0];
		if (!row || row.secret_hash !== hash) return null;
		const now = Date.now();
		const changed =
			row.node_id !== info.node_id ||
			row.public_url !== info.public_url ||
			row.version !== info.version ||
			!!row.share_internet !== info.share_internet ||
			!!row.remote_work !== info.remote_work;
		if (
			!row.revoked_at &&
			(changed || !row.last_heartbeat_at || now - row.last_heartbeat_at >= HEARTBEAT_WRITE_MS)
		) {
			this.sql.exec(
				"UPDATE servers SET last_heartbeat_at = ?, node_id = ?, public_url = ?, version = ?, share_internet = ?, remote_work = ? WHERE id = ?",
				now,
				info.node_id,
				info.public_url,
				info.version,
				info.share_internet ? 1 : 0,
				info.remote_work ? 1 : 0,
				id,
			);
		}
		return {
			reply: {
				revoked: !!row.revoked_at,
				name: row.name,
				token_version: this.tokenVersion(),
				skills_revision: this.ctx.storage.kv.get<number>("skills_revision") ?? 0,
				prompts_revision: this.ctx.storage.kv.get<number>("prompts_revision") ?? 0,
				peers: row.revoked_at ? [] : this.peersOf(id),
			},
		};
	}

	/** The account's other live servers that can be dialled over iroh. */
	private peersOf(serverId: string) {
		return this.sql
			.exec<{
				id: string;
				name: string;
				node_id: string;
				platform: string;
				version: string;
				last_heartbeat_at: number | null;
				share_internet: number;
				remote_work: number;
			}>(
				"SELECT id, name, node_id, platform, version, last_heartbeat_at, share_internet, remote_work FROM servers WHERE revoked_at IS NULL AND node_id != '' AND id != ? ORDER BY created_at",
				serverId,
			)
			.toArray()
			.map((p) => ({
				...p,
				share_internet: !!p.share_internet,
				remote_work: !!p.remote_work,
			}));
	}
}
