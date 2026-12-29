import type { Transport } from "$lib/core/transport.ts";

export type AppViewRequest = {
	serverId: string;
	tool: string;
	resourceUri: string;
	toolInput: unknown;
	toolResult: unknown;
	nonce: string;
	sessionId: string;
	/** Where the server reads a result the history page left out. */
	messageId?: string;
	callId?: string;
};

export class McpService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	/** The page that frames one tool result's view. It is fetched with the header, so no token sits in a URL the view could read. */
	async appView(request: AppViewRequest, signal?: AbortSignal): Promise<string> {
		const body = {
			...request,
			theme: "dark",
			platform: "web",
			maxHeight: 640,
			scrollHandoff: false,
		};
		const bytes = await this.#http.bytes("/api/mcp/apps/view", { method: "POST", body, slow: true, signal });
		return new TextDecoder().decode(bytes);
	}

	/** A `tools/call` or `resources/read` the view sent to its own server. */
	appRpc(serverId: string, method: string, params: unknown): Promise<unknown> {
		return this.#http.data("/api/mcp/apps/rpc", { method: "POST", body: { serverId, method, params }, slow: true });
	}
}
