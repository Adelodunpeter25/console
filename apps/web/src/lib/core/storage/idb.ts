import type { KeyValueStorage } from "../account.ts";

/** IndexedDB holds the app's client state; localStorage is only read once to migrate old data. */
const DB_NAME = "console-web";
const STORE = "kv";
const MIGRATE_PREFIX = "console.";

function openDatabase(): Promise<IDBDatabase> {
	return new Promise((resolve, reject) => {
		const request = indexedDB.open(DB_NAME, 1);
		request.onupgradeneeded = () => {
			if (!request.result.objectStoreNames.contains(STORE)) request.result.createObjectStore(STORE);
		};
		request.onsuccess = () => resolve(request.result);
		request.onerror = () => reject(request.error);
	});
}

function tx(db: IDBDatabase, mode: IDBTransactionMode): IDBObjectStore {
	return db.transaction(STORE, mode).objectStore(STORE);
}

function request<T>(req: IDBRequest<T>): Promise<T> {
	return new Promise((resolve, reject) => {
		req.onsuccess = () => resolve(req.result);
		req.onerror = () => reject(req.error);
	});
}

/**
 * Loads the app's storage from IndexedDB before the UI mounts.
 *
 * The returned `KeyValueStorage` is synchronous so the existing account and
 * layout code works unchanged; writes go through to IndexedDB in order. Keys
 * left in localStorage by older builds are moved over on the first run.
 */
export async function openStorage(): Promise<KeyValueStorage> {
	let db: IDBDatabase;
	try {
		db = await openDatabase();
	} catch {
		return localStorage;
	}

	const cache = new Map<string, string>();
	try {
		const [keys, values] = await Promise.all([request(tx(db, "readonly").getAllKeys()), request(tx(db, "readonly").getAll())]);
		for (let i = 0; i < keys.length; i += 1) cache.set(String(keys[i]), String(values[i] ?? ""));
	} catch {
		// An unreadable store starts empty rather than blocking sign-in.
	}

	// Move anything the localStorage-era app saved, then drop the duplicates.
	const legacy: string[] = [];
	for (let i = 0; i < localStorage.length; i += 1) {
		const key = localStorage.key(i);
		if (key?.startsWith(MIGRATE_PREFIX)) legacy.push(key);
	}
	if (legacy.length) {
		for (const key of legacy) {
			const value = localStorage.getItem(key);
			if (value === null) continue;
			if (!cache.has(key)) {
				cache.set(key, value);
				try {
					await request(tx(db, "readwrite").put(value, key));
				} catch {
					// Keep the value in localStorage if the copy fails.
					continue;
				}
			}
			localStorage.removeItem(key);
		}
	}

	let writes = Promise.resolve();
	const write = (work: () => Promise<void>) => {
		writes = writes.then(work).catch(() => undefined);
	};

	return {
		getItem: (key) => cache.get(key) ?? null,
		setItem: (key, value) => {
			cache.set(key, value);
			write(async () => {
				await request(tx(db, "readwrite").put(value, key));
			});
		},
		removeItem: (key) => {
			cache.delete(key);
			write(async () => {
				await request(tx(db, "readwrite").delete(key));
			});
		},
	};
}
