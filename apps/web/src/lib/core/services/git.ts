import type { Transport } from "$lib/core/transport.ts";
import { decode } from "$lib/core/types/common.ts";
import { GitBranchesResponseSchema } from "$lib/gen/console/v1/git_pb";

export type Branch = { name: string; current: boolean; remote: boolean };

export class GitService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	async branches(path: string, signal?: AbortSignal): Promise<{ isRepository: boolean; branches: Branch[] }> {
		const data = await this.#http.data(`/api/git/branches?path=${encodeURIComponent(path)}`, { signal });
		const reply = decode(GitBranchesResponseSchema, data);
		return {
			isRepository: reply.isGitRepository,
			branches: reply.branches.map(({ name, current, remote }) => ({ name, current, remote })),
		};
	}

	async checkout(path: string, branch: string) {
		await this.#http.envelope("/api/git/checkout", { method: "POST", body: { path, branch } });
	}
}
