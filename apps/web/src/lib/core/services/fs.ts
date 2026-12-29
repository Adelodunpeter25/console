import { FsExistsResultSchema } from "$lib/gen/console/v1/fs_pb";
import type { Transport } from "../transport.ts";
import { decode } from "../types/common.ts";

const query = (path: string) => new URLSearchParams({ path }).toString();

/** Files on the server's machine: whether they exist, and the bytes of the ones a chat shows. */
export class FsService {
	readonly #http: Transport;
	readonly #exists = new Map<string, Promise<boolean>>();
	readonly #images = new Map<string, Promise<string>>();

	constructor(http: Transport) {
		this.#http = http;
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
