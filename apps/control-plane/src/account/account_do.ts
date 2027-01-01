import { checkCode, randomToken, sha256Hex } from "../crypto.ts";
import { PromptStore } from "./store/prompts.ts";

export const REQUEST_TTL_MS = 10 * 60 * 1000;

export type PendingEnrollment = {
	id: string;
	machine_name: string;
	platform: string;
	ip: string;
	check_code: string;
	created_at: number;
	expires_at: number;
};

/** One instance per account id: sessions and devices, then servers, then enrollment requests. */
export class Account extends PromptStore {
	/** An email-based enrollment request from a machine. Returns the polling token and the check code both sides display. */
	async requestEnrollment(machineName: string, platform: string, ip: string, secretHash: string) {
		const id = crypto.randomUUID().slice(0, 8);
		const secret = randomToken(16);
		const pollHash = await sha256Hex(secret);
		const check = checkCode();
		const now = Date.now();
		this.sql.exec("DELETE FROM enroll_requests WHERE expires_at < ?", now - REQUEST_TTL_MS);
		this.sql.exec(
			"INSERT INTO enroll_requests (id, poll_hash, secret_hash, machine_name, platform, ip, check_code, created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
			id,
			pollHash,
			secretHash,
			machineName,
			platform,
			ip,
			check,
			now,
			now + REQUEST_TTL_MS,
		);
		return { id, secret, check_code: check, expires_at: now + REQUEST_TTL_MS };
	}

	pendingEnrollments(): PendingEnrollment[] {
		return this.sql
			.exec<PendingEnrollment>(
				"SELECT id, machine_name, platform, ip, check_code, created_at, expires_at FROM enroll_requests WHERE status = 'pending' AND expires_at > ? ORDER BY created_at",
				Date.now(),
			)
			.toArray();
	}

	/** Everything the Account page shows, in one round trip. */
	overview(sessionId: string) {
		return {
			servers: this.listServers(),
			devices: this.listDevices(sessionId),
			enrollments: this.pendingEnrollments(),
			skills: this.listSkills(),
			prompts: this.listPrompts(),
		};
	}

	/** Approving creates the server. Returns the new server, or null if the request is not pending. */
	resolveEnrollment(
		id: string,
		approve: boolean,
		nameOverride: string,
	): { server_id: string } | { rejected: true } | null {
		const r = this.sql
			.exec<{ machine_name: string; platform: string; secret_hash: string }>(
				"SELECT machine_name, platform, secret_hash FROM enroll_requests WHERE id = ? AND status = 'pending' AND expires_at > ?",
				id,
				Date.now(),
			)
			.toArray()[0];
		if (!r) return null;
		if (!approve) {
			this.sql.exec("UPDATE enroll_requests SET status = 'rejected' WHERE id = ?", id);
			return { rejected: true };
		}
		const serverId = this.createServer(nameOverride || r.machine_name, r.platform, r.secret_hash);
		this.sql.exec(
			"UPDATE enroll_requests SET status = 'approved', server_id = ? WHERE id = ?",
			serverId,
			id,
		);
		return { server_id: serverId };
	}

	async enrollmentStatus(
		id: string,
		secret: string,
	): Promise<{ status: string; server_id?: string } | null> {
		const hash = await sha256Hex(secret);
		const r = this.sql
			.exec<{ poll_hash: string; status: string; server_id: string | null; expires_at: number }>(
				"SELECT poll_hash, status, server_id, expires_at FROM enroll_requests WHERE id = ?",
				id,
			)
			.toArray()[0];
		if (!r || r.poll_hash !== hash) return null;
		if (r.status === "pending" && r.expires_at < Date.now()) return { status: "expired" };
		return r.server_id ? { status: r.status, server_id: r.server_id } : { status: r.status };
	}
}
