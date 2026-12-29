import {
	ProviderCatalogEntrySchema,
	ProviderModelsResponseSchema,
} from "../../gen/console/v1/catalog_pb";
import { ListFavoritesResponseSchema } from "../../gen/console/v1/favorites_pb";
import type { Transport } from "../transport.ts";
import { decode, decodeList } from "../types/common.ts";
import {
	type ModelInfo,
	modelFrom,
	type ProviderInfo,
	providerFrom,
	type SelectedModel,
} from "../types/model.ts";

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
		const data = await this.#http.data("/api/model-favorites", { signal });
		if (!data) return [];
		return decode(ListFavoritesResponseSchema, data).favorites.map(({ provider, modelId }) => ({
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
