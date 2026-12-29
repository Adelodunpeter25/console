import { FsExistsResultSchema } from "$lib/gen/console/v1/fs_pb";
import { decode } from "../types/common.ts";
import type { Transport } from "../transport.ts";

const query = (path: string) => new URLSearchParams({ path }).toString();

/** Files on the server's machine: whether they exist, and the bytes of the ones a chat shows. */
export class FsService {
	readonly #http: Transport;
	readonly #exists = new Map<string, Promise<boolean>>();

	constructor(http: Transport) {
		this.#http = http;
	}

	/** Cached for the life of the page, since a chat names the same files again and again. */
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

	/** A picture's bytes. The route wants the header, so it cannot be an <img> address. */
	image = (path: string, signal?: AbortSignal) =>
		this.#http.bytes(`/api/fs/file/raw?${query(path)}`, { signal });

	/** An address a <video> or <audio> element can play. */
	mediaUrl = (path: string) => this.#http.signedUrl(`/api/fs/file/media?${query(path)}`);

	/** One PDF page drawn as a picture. */
	pdfPageUrl = (path: string, page: number) =>
		this.#http.signedUrl(`/api/fs/file/pdf-page?${query(path)}&page=${page}&dpi=110`);
}
