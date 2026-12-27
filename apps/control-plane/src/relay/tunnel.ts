import { DurableObject } from "cloudflare:workers";
import { randomInt, sha256Hex } from "../crypto.ts";
import { bearer } from "../http.ts";
import { T, encode, decode, json, parse, text, type Headers2 } from "./frame.ts";

const CHUNK = 256 * 1024; // Workers cap websocket messages at 1 MiB
const HOP = new Set([
	"connection",
	"keep-alive",
	"transfer-encoding",
	"upgrade",
	"proxy-connection",
	"te",
	"trailer",
]);
const NO_BODY = new Set([101, 204, 205, 304]);
const RESPONSE_TIMEOUT_MS = 120_000;

interface Pending {
	resolve: (r: Response) => void;
	reject: (e: Error) => void;
	controller?: ReadableStreamDefaultController<Uint8Array>;
}

/** One instance per tunnel id: holds the console server's socket and proxies visitors over it. */
export class Tunnel extends DurableObject {
	private pending = new Map<number, Pending>();
	constructor(ctx: DurableObjectState, env: Cloudflare.Env) {
		super(ctx, env);
		this.ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("relay:ping", "relay:pong"));
	}

	private get tokenHash(): string | undefined {
		return this.ctx.storage.kv.get<string>("tokenHash");
	}

	/** Tunnels claimed before owners were recorded rely on `held`: the account says this server has the name. */
	private ownedBy(serverId: string, held: boolean): boolean {
		const owner = this.ctx.storage.kv.get<string>("owner");
		return owner === serverId || (owner === undefined && held);
	}

	/** Takes a free name, or rotates the token of one the server already owns.
	 * Must stay synchronous between the check and the writes. */
	claim(tokenHash: string, serverId: string, held: boolean): boolean {
		if (this.tokenHash && !this.ownedBy(serverId, held)) return false;
		this.ctx.storage.kv.put("tokenHash", tokenHash);
		this.ctx.storage.kv.put("owner", serverId);
		this.disconnect("token rotated");
		return true;
	}

	release(serverId: string): void {
		// Only reached for a name the account says this server holds.
		if (!this.ownedBy(serverId, true)) return;
		this.ctx.storage.kv.delete("tokenHash");
		this.ctx.storage.kv.delete("owner");
		this.disconnect("tunnel released");
	}

	async fetch(request: Request): Promise<Response> {
		const url = new URL(request.url);

		if (!this.tokenHash) return new Response("unknown tunnel", { status: 404 });

		const parts = url.pathname.split("/"); // ["", "connect", name] or ["", name, ...rest]
		if (parts[1] === "connect") return this.acceptServer(request);

		// /<name>/p-<tag>/... targets a forwarded port; the tag is opaque to the relay.
		// Anything else is the console server itself.
		const tag = /^p-[0-9a-f]{8}$/.test(parts[2] ?? "") ? parts[2] : undefined;
		const prefix = tag === undefined ? `/${parts[1]}` : `/${parts[1]}/${tag}`;
		const path = (url.pathname.slice(prefix.length) || "/") + url.search;
		return request.headers.get("upgrade")?.toLowerCase() === "websocket"
			? this.proxyWebSocket(request, path, prefix, tag)
			: this.proxyHttp(request, path, prefix, tag);
	}

	// ---- tunnel side (console server) ----

	private async acceptServer(request: Request): Promise<Response> {
		if (request.headers.get("upgrade") !== "websocket")
			return new Response("expected websocket", { status: 426 });
		const hash = await sha256Hex(bearer(request));
		if (hash !== this.tokenHash) return new Response("forbidden", { status: 403 });

		this.disconnect("replaced");
		const pair = new WebSocketPair();
		this.ctx.acceptWebSocket(pair[1], ["server"]);
		return new Response(null, { status: 101, webSocket: pair[0] });
	}

	private server(): WebSocket | undefined {
		return this.ctx.getWebSockets("server").find((w) => w.readyState === WebSocket.OPEN);
	}

	/** Drops the server's socket along with every stream that was running over it. */
	private disconnect(reason: string) {
		for (const s of this.ctx.getWebSockets("server")) s.close(1012, reason);
		this.dropStreams("tunnel closed");
	}

	private dropStreams(reason: string) {
		for (const p of this.pending.values()) {
			if (p.controller) p.controller.error(new Error(reason));
			else p.reject(new Error(reason));
		}
		this.pending.clear();
		for (const c of this.ctx.getWebSockets())
			if (this.ctx.getTags(c)[0] !== "server") c.close(1012, reason);
	}

	private onServerFrame(buf: ArrayBuffer) {
		const f = decode(buf);
		if (!f) return;
		const p = this.pending.get(f.sid);
		switch (f.type) {
			case T.RES: {
				if (!p) return;
				const { status, headers } = parse<{ status: number; headers: Headers2 }>(f.payload);
				const h = new Headers();
				for (const [k, v] of headers) if (!HOP.has(k.toLowerCase())) h.append(k, v);
				const body = NO_BODY.has(status)
					? null
					: new ReadableStream<Uint8Array>({
							start: (c) => void (p.controller = c),
							cancel: () => {
								this.pending.delete(f.sid);
								this.send(T.RESET, f.sid, "client gone");
							},
						});
				if (!body) this.pending.delete(f.sid);
				// The bytes arrive already encoded; "automatic" would encode them again.
				p.resolve(
					new Response(body, {
						status,
						headers: h,
						encodeBody: h.has("content-encoding") ? "manual" : "automatic",
					}),
				);
				return;
			}
			case T.DATA:
				p?.controller?.enqueue(f.payload);
				return;
			case T.END:
				p?.controller?.close();
				this.pending.delete(f.sid);
				return;
			case T.RESET:
				if (p) {
					this.pending.delete(f.sid);
					if (p.controller) p.controller.error(new Error(text(f.payload)));
					else p.reject(new Error(text(f.payload)));
				}
				for (const c of this.ctx.getWebSockets(`c${f.sid}`)) c.close(1011, "upstream error");
				return;
			case T.WS_TEXT:
			case T.WS_BIN:
				for (const c of this.ctx.getWebSockets(`c${f.sid}`)) {
					c.send(f.type === T.WS_TEXT ? text(f.payload) : f.payload);
				}
				return;
			case T.CLOSE: {
				const { code, reason } = parse<{ code: number; reason: string }>(f.payload);
				for (const c of this.ctx.getWebSockets(`c${f.sid}`)) c.close(safeCode(code), reason);
				return;
			}
		}
	}

	private send(type: number, sid: number, payload?: Uint8Array | string): boolean {
		const s = this.server();
		if (!s) return false;
		s.send(encode(type, sid, payload));
		return true;
	}

	private newSid(): number {
		for (;;) {
			const sid = randomInt(2 ** 32);
			if (!this.pending.has(sid) && this.ctx.getWebSockets(`c${sid}`).length === 0) return sid;
		}
	}

	// ---- visitor side ----

	private async proxyHttp(
		request: Request,
		path: string,
		prefix: string,
		tag?: string,
	): Promise<Response> {
		if (!this.server()) return new Response("tunnel offline", { status: 502 });
		const sid = this.newSid();
		const done = new Promise<Response>((resolve, reject) =>
			this.pending.set(sid, { resolve, reject }),
		);
		// The tunnel can drop while the body is still uploading, before anything awaits this.
		done.catch(() => {});

		this.send(
			T.REQ,
			sid,
			json({ method: request.method, path, tag, headers: forwardHeaders(request, prefix) }),
		);
		if (request.body) {
			const reader = request.body.getReader();
			try {
				for (;;) {
					const { value, done: end } = await reader.read();
					if (end) break;
					for (let i = 0; i < value.length; i += CHUNK)
						this.send(T.DATA, sid, value.subarray(i, i + CHUNK));
				}
			} catch {
				this.pending.delete(sid);
				this.send(T.RESET, sid, "request body aborted");
				return new Response("bad request", { status: 400 });
			}
		}
		this.send(T.END, sid);

		let timedOut = false;
		const timer = setTimeout(() => {
			const p = this.pending.get(sid);
			if (!p) return;
			timedOut = true;
			this.pending.delete(sid);
			this.send(T.RESET, sid, "timed out");
			p.reject(new Error("the server did not answer in time"));
		}, RESPONSE_TIMEOUT_MS);
		try {
			return await done;
		} catch (e) {
			return new Response(`tunnel error: ${(e as Error).message}`, {
				status: timedOut ? 504 : 502,
			});
		} finally {
			clearTimeout(timer);
		}
	}

	private proxyWebSocket(request: Request, path: string, prefix: string, tag?: string): Response {
		if (!this.server()) return new Response("tunnel offline", { status: 502 });
		const sid = this.newSid();
		const pair = new WebSocketPair();
		this.ctx.acceptWebSocket(pair[1], [`c${sid}`]);
		this.send(T.WS_OPEN, sid, json({ path, tag, headers: forwardHeaders(request, prefix) }));
		return new Response(null, { status: 101, webSocket: pair[0] });
	}

	// ---- hibernatable websocket handlers ----

	async webSocketMessage(ws: WebSocket, message: string | ArrayBuffer) {
		const tag = this.ctx.getTags(ws)[0] ?? "";
		if (tag === "server") {
			if (typeof message !== "string") this.onServerFrame(message);
			return;
		}
		const sid = Number(tag.slice(1));
		if (typeof message === "string") this.send(T.WS_TEXT, sid, message);
		else this.send(T.WS_BIN, sid, new Uint8Array(message));
	}

	async webSocketClose(ws: WebSocket, code: number, reason: string) {
		this.onClosed(ws, code, reason);
	}

	async webSocketError(ws: WebSocket) {
		this.onClosed(ws, 1011, "error");
	}

	private onClosed(ws: WebSocket, code: number, reason: string) {
		const tag = this.ctx.getTags(ws)[0] ?? "";
		try {
			ws.close(safeCode(code), reason);
		} catch {}
		if (tag === "server") {
			if (this.server()) return; // a newer connection already took over
			this.dropStreams("tunnel closed");
			return;
		}
		this.send(T.CLOSE, Number(tag.slice(1)), json({ code, reason }));
	}
}

function forwardHeaders(request: Request, prefix: string): Headers2 {
	const out: Headers2 = [];
	for (const [k, v] of request.headers) {
		const l = k.toLowerCase();
		if (
			HOP.has(l) ||
			l.startsWith("cf-") ||
			l.startsWith("sec-websocket-") ||
			l === "host" ||
			l.startsWith("x-forwarded-")
		)
			continue;
		out.push([k, v]);
	}
	out.push(["x-forwarded-prefix", prefix]);
	out.push(["x-forwarded-proto", "https"]);
	out.push(["x-forwarded-host", new URL(request.url).host]);
	return out;
}

// 1005/1006 may not be sent in a close frame.
const safeCode = (c: number) =>
	c === 1000 ||
	(c >= 3000 && c < 5000) ||
	(c >= 1001 && c <= 1014 && c !== 1004 && c !== 1005 && c !== 1006)
		? c
		: 1000;
