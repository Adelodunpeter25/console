import type { Model, ProviderCatalogEntry } from "../../gen/console/v1/catalog_pb";

const LEVELS = ["none", "minimal", "low", "medium", "high", "xhigh", "max"] as const;

export type ThinkingLevel = (typeof LEVELS)[number];

const LEVEL_ALIASES: Record<string, ThinkingLevel> = {
	off: "none",
	med: "medium",
	extra_high: "xhigh",
	"extra-high": "xhigh",
};

export function thinkingLevelFrom(value: string | undefined): ThinkingLevel | undefined {
	const level = value?.toLowerCase() ?? "";
	return LEVELS.find((known) => known === level) ?? LEVEL_ALIASES[level];
}

export const thinkingLevelLabel = (level: ThinkingLevel) =>
	level[0].toUpperCase() + level.slice(1);

/** The provider and model a chat runs on. */
export type SelectedModel = { provider: string; modelId: string };

export type ModelInfo = {
	id: string;
	provider: string;
	contextWindow: number;
	supportsImages: boolean;
	/** Empty when the server declares none. */
	thinkingLevels: ThinkingLevel[];
	defaultThinkingLevel?: ThinkingLevel;
};

export type ProviderInfo = {
	name: string;
	displayName: string;
	description: string;
	authMethod: string;
	/** Only an explicit false hides a provider, so an older server still shows all of them. */
	connected: boolean;
	models: ModelInfo[];
};

export const modelFrom = (model: Model): ModelInfo => ({
	id: model.id,
	provider: model.provider,
	contextWindow: model.contextWindow,
	supportsImages: model.supportsImages,
	thinkingLevels: model.supportedThinkingLevels.flatMap((raw) => thinkingLevelFrom(raw) ?? []),
	defaultThinkingLevel: thinkingLevelFrom(model.defaultThinkingLevel),
});

export const providerFrom = (entry: ProviderCatalogEntry): ProviderInfo => ({
	name: entry.name,
	displayName: entry.displayName,
	description: entry.description,
	authMethod: entry.authMethod,
	connected: entry.connected !== false,
	models: entry.models.map(modelFrom),
});
