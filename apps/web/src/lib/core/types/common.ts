import { type DescMessage, fromJson, type JsonValue, type MessageShape } from "@bufbuild/protobuf";

/**
 * Decodes one protojson value. A newer server may add fields, which must not
 * fail an older client.
 */
export function decode<Desc extends DescMessage>(schema: Desc, value: unknown): MessageShape<Desc> {
	return fromJson(schema, value as JsonValue, { ignoreUnknownFields: true });
}

export const decodeList = <Desc extends DescMessage>(schema: Desc, value: unknown) =>
	(Array.isArray(value) ? value : []).map((item) => decode(schema, item));

/** int64 fields are `bigint` in the generated code and plain numbers everywhere else. */
export const optionalNumber = (value: bigint | undefined) =>
	value === undefined ? undefined : Number(value);

const decoder = new TextDecoder();

/** JSON carried in a `bytes` field; `null` when it is empty or not JSON. */
export function jsonBytes(bytes: Uint8Array): unknown {
	try {
		return JSON.parse(decoder.decode(bytes));
	} catch {
		return null;
	}
}

export type ApprovalMode = "plan-mode" | "full-access";

export const APPROVAL_MODES: readonly {
	value: ApprovalMode;
	label: string;
	description: string;
}[] = [
	{
		value: "plan-mode",
		label: "Plan",
		description: "Read-only mode, no file edits or command execution",
	},
	{
		value: "full-access",
		label: "Full access",
		description: "Full autonomy, runs everything without asking",
	},
];

/** Any older stored value reads as Plan. */
export const approvalModeFrom = (value: string | undefined): ApprovalMode =>
	value === "full-access" ? "full-access" : "plan-mode";
