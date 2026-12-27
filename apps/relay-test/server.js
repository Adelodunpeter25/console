import { createHash } from "node:crypto";
import { WebSocketServer } from "ws";

const readBody = async (req) => {
	const chunks = [];
	for await (const chunk of req) chunks.push(chunk);
	return Buffer.concat(chunks);
};

const sendJson = (res, value) => {
	res.setHeader("content-type", "application/json");
	res.end(JSON.stringify(value));
};

/** Endpoints that each exercise one thing a tunnel can get wrong. */
export function api() {
	return { name: "relay-test-api", configureServer: mount, configurePreviewServer: mount };
}

function mount(server) {
	server.middlewares.use(async (req, res, next) => {
		const url = new URL(req.url, "http://local");
		if (url.pathname === "/api/info") {
			return sendJson(res, { method: req.method, query: url.search, headers: req.headers });
		}
		if (url.pathname === "/api/upload" && req.method === "POST") {
			const body = await readBody(req);
			return sendJson(res, {
				bytes: body.length,
				sha256: createHash("sha256").update(body).digest("hex"),
			});
		}
		if (url.pathname === "/api/events") {
			res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
			let n = 0;
			const timer = setInterval(() => {
				res.write(`data: ${++n}\n\n`);
				if (n === 5) {
					clearInterval(timer);
					res.end();
				}
			}, 500);
			res.on("close", () => clearInterval(timer));
			return;
		}
		next();
	});

	const sockets = new WebSocketServer({ noServer: true });
	// Vite's own HMR socket shares this server, so only take our path.
	server.httpServer.on("upgrade", (req, socket, head) => {
		if (new URL(req.url, "http://local").pathname !== "/api/ws") return;
		sockets.handleUpgrade(req, socket, head, (ws) => {
			ws.on("message", (data, binary) => ws.send(data, { binary }));
		});
	});
}
