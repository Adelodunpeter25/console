import type { Transport } from "../transport.ts";

export type TerminalSpawn = {
	cwd: string;
	cols: number;
	rows: number;
	/** An existing shell to reattach to, from a previous spawn. */
	session?: string;
};

/** The terminal websocket. A browser cannot send headers on a socket, so the token rides in the query. */
export class TerminalService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	async url(spawn: TerminalSpawn): Promise<string> {
		const address = await this.#http.signedUrl(
			`/api/terminals?cwd=${encodeURIComponent(spawn.cwd)}&cols=${spawn.cols}&rows=${spawn.rows}&proto=binary`,
		);
		if (spawn.session) return `${address}&session=${encodeURIComponent(spawn.session)}`;
		return address;
	}
}
