// Relative to the page, so the same build works at / and under /<name>/p-<tag>/.
const at = (path) => new URL(path, document.baseURI);

const expect = (ok, message) => {
	if (!ok) throw new Error(message);
};

const hex = async (bytes) =>
	Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)), (b) =>
		b.toString(16).padStart(2, "0"),
	).join("");

async function get() {
	const res = await fetch(at("api/info?q=hello%20world"));
	expect(res.ok, `HTTP ${res.status}`);
	const info = await res.json();
	expect(info.query === "?q=hello%20world", `query arrived as ${info.query}`);
	return `host ${info.headers.host}, prefix ${info.headers["x-forwarded-prefix"] ?? "none"}`;
}

async function upload() {
	// Larger than one relay frame (256 KiB). getRandomValues caps at 64 KiB a call.
	const body = new Uint8Array(2 * 1024 * 1024);
	for (let i = 0; i < body.length; i += 65536) crypto.getRandomValues(body.subarray(i, i + 65536));
	const res = await fetch(at("api/upload"), { method: "POST", body });
	expect(res.ok, `HTTP ${res.status}`);
	const got = await res.json();
	expect(got.bytes === body.length, `sent ${body.length} bytes, server got ${got.bytes}`);
	if (crypto.subtle) expect(got.sha256 === (await hex(body)), "bytes were changed on the way");
	return "2 MB arrived intact";
}

function events() {
	return new Promise((resolve, reject) => {
		const source = new EventSource(at("api/events"));
		const times = [];
		source.onmessage = (e) => {
			times.push(performance.now());
			if (e.data !== "5") return;
			source.close();
			const spread = times.at(-1) - times[0];
			if (spread < 1000) reject(new Error("events were buffered and arrived together"));
			else resolve(`5 events streamed over ${Math.round(spread)} ms`);
		};
		source.onerror = () => {
			source.close();
			reject(new Error(`stream failed after ${times.length} events`));
		};
	});
}

function socket() {
	return new Promise((resolve, reject) => {
		const url = at("api/ws");
		url.protocol = url.protocol.replace("http", "ws");
		const ws = new WebSocket(url);
		ws.binaryType = "arraybuffer";
		const started = performance.now();
		ws.onopen = () => ws.send("ping");
		ws.onmessage = (e) => {
			if (e.data === "ping") return ws.send(new Uint8Array([1, 2, 3]));
			const bytes = new Uint8Array(e.data);
			ws.close();
			if (bytes.join() === "1,2,3")
				resolve(`text and binary echoed in ${Math.round(performance.now() - started)} ms`);
			else reject(new Error("binary message was changed"));
		};
		ws.onerror = () => reject(new Error("websocket failed"));
	});
}

export const checks = [
	{ id: "get", label: "Request with a query", run: get },
	{ id: "upload", label: "Large upload", run: upload },
	{ id: "events", label: "Live events (SSE)", run: events },
	{ id: "socket", label: "WebSocket", run: socket },
];
