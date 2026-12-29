import { expect, test } from "vitest";
import { decode, decodeList } from "$lib/core/types/common.ts";
import { modelFrom, providerFrom } from "$lib/core/types/model.ts";
import {
	ProviderCatalogEntrySchema,
	ProviderModelsResponseSchema,
} from "$lib/gen/console/v1/catalog_pb";
import { fixture } from "./fixture.ts";

test("decodes the golden provider catalog", () => {
	const [codex, empty] = decodeList(
		ProviderCatalogEntrySchema,
		fixture("catalog/providers.json"),
	).map(providerFrom);
	expect(codex.displayName).toBe("Codex");
	expect(codex.connected).toBe(true);
	expect(codex.models[0]).toEqual({
		id: "gpt-5",
		provider: "codex",
		contextWindow: 272000,
		supportsImages: true,
		thinkingLevels: ["low", "high"],
		defaultThinkingLevel: "medium",
	});
	expect(codex.models[1].supportsImages).toBe(false);
	expect(empty.models).toEqual([]);
	expect(empty.connected).toBe(false);
});

test("decodes the golden live model list", () => {
	const reply = decode(ProviderModelsResponseSchema, fixture("catalog/provider_models.json"));
	expect(reply.provider).toBe("codex");
	expect(reply.models.map(modelFrom)[0].contextWindow).toBe(272000);
});
