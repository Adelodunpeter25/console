import { sleep } from "$lib/core/abort.ts";
import type { ProviderService } from "$lib/core/services/provider.ts";
import { type Readable, Store } from "$lib/core/store.ts";
import type { ModelInfo, ProviderInfo, SelectedModel } from "$lib/core/types/model.ts";
import { coalesce } from "./coalesce.ts";

const LOAD_ATTEMPTS = 3;

/** The providers a server offers with their models, and the models the user marked. */
export class Catalog {
	readonly #service: ProviderService;
	readonly #providers = new Store<readonly ProviderInfo[]>([]);
	readonly #favorites = new Store<readonly SelectedModel[]>([]);

	constructor(service: ProviderService) {
		this.#service = service;
	}

	/** Only the providers the user has connected. */
	get providers(): Readable<readonly ProviderInfo[]> {
		return this.#providers;
	}

	get favorites(): Readable<readonly SelectedModel[]> {
		return this.#favorites;
	}

	model = ({ provider, modelId }: SelectedModel): ModelInfo | undefined =>
		this.#providers
			.get()
			.find(({ name }) => name === provider)
			?.models.find(({ id }) => id === modelId);

	readonly load = coalesce(async () => {
		await Promise.all([this.#loadProviders(), this.#loadFavorites()]);
	});

	/** Marks a model on every device of the account. Throws when the server refuses. */
	async setFavorite(model: SelectedModel, favorite: boolean) {
		const before = this.#favorites.get();
		const others = before.filter((marked) => !isSameModel(marked, model));
		this.#favorites.set(favorite ? [...others, model] : others);
		try {
			await this.#service.setFavorite(model, favorite);
		} catch (error) {
			this.#favorites.set(before);
			throw error;
		}
	}

	async #loadProviders() {
		const listed = await retried(() => this.#service.list());
		if (!listed) return;
		const offered = listed.filter(({ connected }) => connected);
		// Models already loaded live stay until the new lists arrive.
		const shown = new Map(this.#providers.get().map(({ name, models }) => [name, models]));
		this.#providers.set(
			offered.map((provider) => ({
				...provider,
				models: shown.get(provider.name) ?? provider.models,
			})),
		);
		await Promise.all(offered.map(({ name }) => this.#loadModels(name)));
	}

	async #loadModels(name: string) {
		const models = await retried(() => this.#service.models(name));
		// An empty list means the provider could not be asked, not that it has no models.
		if (!models?.length) return;
		this.#providers.update((providers) =>
			providers.map((provider) => (provider.name === name ? { ...provider, models } : provider)),
		);
	}

	async #loadFavorites() {
		const favorites = await retried(() => this.#service.favorites());
		if (favorites) this.#favorites.set(favorites);
	}
}

const isSameModel = (a: SelectedModel, b: SelectedModel) =>
	a.provider === b.provider && a.modelId === b.modelId;

/** The answer, or `undefined` when none of the attempts brought one. */
async function retried<T>(request: () => Promise<T>): Promise<T | undefined> {
	for (let attempt = 1; ; attempt += 1) {
		try {
			return await request();
		} catch {
			if (attempt >= LOAD_ATTEMPTS) return undefined;
			await sleep(2 ** attempt * 1000);
		}
	}
}
