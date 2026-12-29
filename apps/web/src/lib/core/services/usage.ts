import type { Transport } from "$lib/core/transport.ts";
import { decode } from "$lib/core/types/common.ts";
import { type UsageReport, usageReportFrom } from "$lib/core/types/usage.ts";
import { UsageReportSchema } from "$lib/gen/console/v1/usage_pb";

/** Quota reports of the provider accounts on the server. */
export class UsageService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	/** A signed-out provider has no report and is left out. */
	async all(signal?: AbortSignal): Promise<UsageReport[]> {
		const data = (await this.#http.data("/api/usage", { signal })) as Record<
			string,
			unknown
		> | null;
		return Object.values(data ?? {}).flatMap(report);
	}

	async provider(id: string, signal?: AbortSignal): Promise<UsageReport | undefined> {
		return report(
			await this.#http.data(`/api/providers/${encodeURIComponent(id)}/usage`, { signal }),
		)[0];
	}
}

const report = (value: unknown) =>
	value ? [usageReportFrom(decode(UsageReportSchema, value))] : [];
