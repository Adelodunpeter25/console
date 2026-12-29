import type { UsageReport as WireReport } from "../../gen/console/v1/usage_pb";
import { limitTone, type UsageTone } from "../../shared/usage.ts";
import { optionalNumber } from "./common.ts";

/** One quota of a provider account. */
export type UsageLimit = {
	id: string;
	label: string;
	/** 0 to 100; absent when the provider gave no usage. */
	usedPercent?: number;
	/** "42%", "812 used", or "3.2h/5.0h"; written by the server. */
	valueLabel?: string;
	/** "resets in 3h 20m"; written by the server. */
	resetLabel?: string;
	resetsAt?: number;
	tone: UsageTone;
	tier?: string;
	modelId?: string;
};

export type UsageReport = { provider: string; fetchedAt: number; limits: UsageLimit[] };

const TONES: readonly string[] = ["normal", "warning", "danger"];

export const usageReportFrom = (report: WireReport): UsageReport => ({
	provider: report.provider,
	fetchedAt: Number(report.fetchedAt),
	limits: report.limits.map(({ id, label, amount, window, scope, status, tone }) => ({
		id,
		label,
		usedPercent: amount?.usedPercent,
		valueLabel: amount?.valueLabel,
		resetLabel: window?.resetLabel,
		resetsAt: optionalNumber(window?.resetsAt),
		tone: TONES.includes(tone)
			? (tone as UsageTone)
			: limitTone(status ?? "", amount?.usedPercent ?? 0),
		tier: scope?.tier,
		modelId: scope?.modelId,
	})),
});
