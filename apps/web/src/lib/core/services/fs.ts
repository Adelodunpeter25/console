import { FsBrowseResultSchema, FsExistsResultSchema, FsFileContentSchema, SaveFileResponseSchema } from "$lib/gen/console/v1/fs_pb";
import { HttpError } from "../errors.ts";
import type { Transport } from "../transport.ts";
import { decode } from "../types/common.ts";

const query = (path: string) => new URLSearchParams({ path }).toString();

/** The file was saved by someone else between the read and the save. */
export class FileChangedError extends Error {
	constructor() {
		super("The file changed on disk. Reload it and apply your edit again.");
		this.name = "FileChangedError";
	}
}

/** One row of a directory listing. */
export type DirEntry = {
	name: string;
	path: string;
	isDir: boolean;
	size?: number;
	previewKind?: string;
	iconKey?: string;
	isHidden: boolean;
};

/** One row of the flat /api/fs/entries list; clients rebuild the tree. */
export type FsEntry = {
	name: string;
	path: string;
	isDir: boolean;
	size?: number;
	previewKind?: string;
	iconKey?: string;
	isHidden: boolean;
};

/** Files on the server's machine: whether they exist, and the bytes of the ones a chat shows. */
export class FsService {
	readonly #http: Transport;
	readonly #exists = new Map<string, Promise<boolean>>();
	readonly #images = new Map<string, Promise<string>>();

	constructor(http: Transport) {
		this.#http = http;
	}

	/** Lists one directory. */
	async browse(
		path: string,
		options: { hidden?: boolean; signal?: AbortSignal } = {},
	): Promise<{ path: string; parent?: string; entries: DirEntry[] }> {
		const params = new URLSearchParams({ path });
		if (options.hidden) params.set("hidden", "true");
		const data = await this.#http.data(`/api/fs/browse?${params}`, { signal: options.signal });
		const reply = decode(FsBrowseResultSchema, data);
		return {
			path: reply.currentPath,
			parent: reply.parentPath || undefined,
			entries: reply.entries.map((entry) => ({
				name: entry.name,
				path: entry.path,
				isDir: entry.isDir,
				size: entry.size === undefined ? undefined : Number(entry.size),
				previewKind: entry.previewKind || undefined,
				iconKey: entry.iconKey || undefined,
				isHidden: entry.isHidden,
			})),
		};
	}

	/** The flat project tree the Files tab renders, hidden files included. */
	async entries(path: string, depth = 25, signal?: AbortSignal): Promise<FsEntry[]> {
		const params = new URLSearchParams({ path, depth: String(depth), hidden: "true" });
		const body = (await this.#http.data(`/api/fs/entries?${params}`, { signal })) as Record<string, unknown>[];
		return body.map((entry) => ({
			name: String(entry.name ?? ""),
			path: String(entry.path ?? ""),
			isDir: Boolean(entry.isDir),
			size: entry.size === undefined || entry.size === null ? undefined : Number(entry.size),
			previewKind: typeof entry.previewKind === "string" && entry.previewKind ? entry.previewKind : undefined,
			iconKey: typeof entry.iconKey === "string" && entry.iconKey ? entry.iconKey : undefined,
			isHidden: Boolean(entry.isHidden),
		}));
	}

	/** Deletes one file. */
	async deleteFile(path: string): Promise<void> {
		await this.#http.data(`/api/fs/file?${query(path)}`, { method: "DELETE" });
	}

	/** Deletes a directory and everything under it. */
	async deleteDir(path: string): Promise<void> {
		await this.#http.data(`/api/fs/dir?${query(path)}`, { method: "DELETE" });
	}

	/** The text of one file, with the ETag a save is checked against. */
	async read(path: string, signal?: AbortSignal): Promise<{ content: string; etag?: string }> {
		const { body, headers } = await this.#http.envelopeWithHeaders(`/api/fs/file?${query(path)}`, { signal });
		const reply = decode(FsFileContentSchema, body.data);
		return { content: reply.content, etag: headers.get("ETag") || undefined };
	}

	/** Saves a file, refusing with `fileChanged` when it moved on disk since it was read. */
	async save(path: string, content: string, etag?: string): Promise<{ etag?: string }> {
		try {
			const data = await this.#http.data("/api/fs/save", { method: "POST", body: { path, content, baseEtag: etag } });
			return { etag: decode(SaveFileResponseSchema, data).etag || undefined };
		} catch (error) {
			if (error instanceof HttpError && error.status === 409) throw new FileChangedError();
			throw error;
		}
	}

	/** Cached, since a chat names the same files again and again. */
	exists(path: string): Promise<boolean> {
		let known = this.#exists.get(path);
		if (!known) {
			known = this.#http
				.data(`/api/fs/exists?${query(path)}`)
				.then((data) => {
					const found = decode(FsExistsResultSchema, data);
					return found.exists === true && found.isDir !== true;
				})
				.catch(() => false);
			this.#exists.set(path, known);
		}
		return known;
	}

	/**
	 * An address for a picture. Its route wants the header, which an <img> cannot send,
	 * so the bytes are fetched and handed over as a blob.
	 */
	imageUrl(path: string): Promise<string> {
		let known = this.#images.get(path);
		if (!known) {
			known = this.#http
				.bytes(`/api/fs/file/raw?${query(path)}`)
				.then((bytes) => URL.createObjectURL(new Blob([bytes as BlobPart])));
			this.#images.set(path, known);
			known.catch(() => this.#images.delete(path));
		}
		return known;
	}

	/** The text of a file, for a preview. */
	async text(path: string): Promise<string> {
		const data = (await this.#http.data(`/api/fs/file?${query(path)}`)) as { content?: string } | null;
		return data?.content ?? "";
	}

	/** The file's bytes, for saving it; this route wants the header, so no address can stand for it. */
	download = (path: string) => this.#http.bytes(`/api/fs/file/download?${query(path)}`);

	/** An address a new tab can show an HTML file from. */
	htmlUrl = (path: string) => this.#http.signedUrl(`/api/fs/file/html?${query(path)}`);

	/** An address a <video> or <audio> element can play. */
	mediaUrl = (path: string) => this.#http.signedUrl(`/api/fs/file/media?${query(path)}`);

	/** One PDF page drawn as a picture. */
	pdfPageUrl = (path: string, page: number) =>
		this.#http.signedUrl(`/api/fs/file/pdf-page?${query(path)}&page=${page}&dpi=110`);
}
