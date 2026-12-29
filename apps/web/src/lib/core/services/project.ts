import { ProjectInfoSchema } from "../../gen/console/v1/project_pb";
import type { Transport } from "../transport.ts";
import { decodeList } from "../types/common.ts";
import { type Project, projectFrom } from "../types/project.ts";

export class ProjectService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	async list(options: { signal?: AbortSignal; timeoutMs?: number } = {}): Promise<Project[]> {
		return decodeList(ProjectInfoSchema, await this.#http.data("/api/projects", options)).map(
			projectFrom,
		);
	}
}
