import type { Transport } from "$lib/core/transport.ts";
import { decode, decodeList } from "$lib/core/types/common.ts";
import {
	type ModelInfo,
	modelFrom,
	type ProviderInfo,
	providerFrom,
	type SelectedModel,
} from "$lib/core/types/model.ts";
import {
	ProviderCatalogEntrySchema,
	ProviderModelsResponseSchema,
} from "$lib/gen/console/v1/catalog_pb";
import { ModelFavoriteSchema } from "$lib/gen/console/v1/favorites_pb";

export class ProviderService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	async list(signal?: AbortSignal): Promise<ProviderInfo[]> {
		const data = await this.#http.data("/api/providers", { signal });
		return decodeList(ProviderCatalogEntrySchema, data).map(providerFrom);
	}

	/** One provider's live list, which can be newer than the catalog's. */
	async models(provider: string, signal?: AbortSignal): Promise<ModelInfo[]> {
		const data = await this.#http.data(`/api/providers/${encodeURIComponent(provider)}/models`, {
			signal,
		});
		return data ? decode(ProviderModelsResponseSchema, data).models.map(modelFrom) : [];
	}

	async favorites(signal?: AbortSignal): Promise<SelectedModel[]> {
		// The server sends the bare array, not the list message that wraps it.
		const data = await this.#http.data("/api/model-favorites", { signal });
		return decodeList(ModelFavoriteSchema, data).map(({ provider, modelId }) => ({
			provider,
			modelId,
		}));
	}

	async setFavorite({ provider, modelId }: SelectedModel, favorite: boolean) {
		await this.#http.envelope("/api/model-favorites", {
			method: "PUT",
			body: { provider, modelId, favorite },
		});
	}
}
