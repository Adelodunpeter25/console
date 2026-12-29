import type { Transport } from "$lib/core/transport.ts";
import { decodeList } from "$lib/core/types/common.ts";
import { type Project, projectFrom } from "$lib/core/types/project.ts";
import { ProjectInfoSchema } from "$lib/gen/console/v1/project_pb";

export class ProjectService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	async list(
		options: { signal?: AbortSignal; timeoutMs?: number } = {},
	): Promise<{ items: Project[]; seq?: bigint }> {
		const { data, seq } = await this.#http.envelope("/api/projects", options);
		return { items: decodeList(ProjectInfoSchema, data).map(projectFrom), seq };
	}
}
