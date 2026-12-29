import { ProjectInfoSchema } from "../../gen/console/v1/project_pb";
import type { Transport } from "../transport.ts";
import { decodeList } from "../types/common.ts";
import { type Project, projectFrom } from "../types/project.ts";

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
