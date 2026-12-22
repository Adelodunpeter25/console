// End-to-end check against a deployed relay: node scripts/smoke.mjs https://control-plane.<acct>.workers.dev
// Acts as a tiny console server (http + websocket echo) and a visitor. Visitors reach a
// forwarded port at /<name>/p-<tag>/...; the tag here is arbitrary because the fake server accepts any.
import http from "node:http";
import WebSocket, { WebSocketServer } from "ws";

const base = process.argv[2]?.replace(/\/$/, "");
if (process.argv[3] === "account") {
	const call = async (path, method, body, token) => {
		const r = await fetch(base + path, { method, headers: { "content-type": "application/json", ...(token ? { authorization: "Bearer " + token } : {}) }, body: body && JSON.stringify(body) });
		return { status: r.status, json: await r.json().catch(() => ({})) };
	};
	const eq = (name, got, want) => { if (got !== want) { console.error("FAIL", name, got, want); process.exit(1); } console.log("ok  ", name); };
	const email = `smoke-${Date.now()}@example.com`;
	eq("signup", (await call("/v1/auth/signup", "POST", { email, password: "hunter2hunter2", display_name: "Smoke" })).status, 201);
	eq("duplicate", (await call("/v1/auth/signup", "POST", { email: email.toUpperCase(), password: "hunter2hunter2", display_name: "Smoke" })).status, 409);
	eq("bad password", (await call("/v1/auth/login", "POST", { email, password: "nope-nope-nope" })).status, 401);
	const l = await call("/v1/auth/login", "POST", { email, password: "hunter2hunter2" });
	eq("login", l.status, 200);
	eq("me", (await call("/v1/me", "GET", undefined, l.json.token)).json.account.display_name, "Smoke");
	eq("me anon", (await call("/v1/me", "GET")).status, 401);
	eq("keys", (await call("/.well-known/console-keys", "GET")).json.keys[0].alg, "ES256");
	const tok = l.json.token;
	const sha = async (s) => Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s))), (b) => b.toString(16).padStart(2, "0")).join("");
	const secretA = "a".repeat(40), secretB = "b".repeat(40);
	// headless code
	const code = (await call("/v1/app/enroll-codes", "POST", {}, tok)).json.code;
	eq("code shape", /^[A-Z0-9]{4}-[A-Z0-9]{4}$/.test(code), true);
	const red = await call("/v1/enroll/code", "POST", { code: code.toLowerCase(), secret_hash: await sha(secretA), machine_name: "box", platform: "linux" });
	eq("redeem", red.status, 201);
	eq("redeem twice", (await call("/v1/enroll/code", "POST", { code, secret_hash: await sha(secretA) })).status, 400);
	// email request, approved from the app
	const rq = await call("/v1/enroll/request", "POST", { email, secret_hash: await sha(secretB), machine_name: "mac", platform: "darwin" });
	eq("request", rq.status, 200);
	eq("status pending", (await call("/v1/enroll/status?request=" + rq.json.request, "GET")).json.status, "pending");
	const pend = (await call("/v1/app/enrollments", "GET", undefined, tok)).json.enrollments;
	eq("pending listed", pend.length, 1);
	eq("check code matches", pend[0].check_code, rq.json.check_code);
	const ap = await call(`/v1/app/enrollments/${pend[0].id}/approve`, "POST", { name: "My Mac" }, tok);
	eq("approve", ap.status, 200);
	eq("status approved", (await call("/v1/enroll/status?request=" + rq.json.request, "GET")).json.server_id, ap.json.server_id);
	const unknown = await call("/v1/enroll/request", "POST", { email: "nobody-" + Date.now() + "@example.com", secret_hash: await sha(secretB) });
	eq("unknown email looks the same", unknown.status, 200);
	eq("unknown email stays pending", (await call("/v1/enroll/status?request=" + unknown.json.request, "GET")).json.status, "pending");
	const servers = (await call("/v1/app/servers", "GET", undefined, tok)).json.servers;
	eq("two servers", servers.length, 2);
	eq("server list has an address field", "base_url" in servers[0] && "iroh_url" in servers[0], true);
	const addrs = (await call("/v1/app/server-addresses", "GET", undefined, tok)).json.servers;
	eq("startup addresses", addrs.length, 2);
	eq("startup addresses are minimal", Object.keys(addrs[0]).sort().join(","), "base_url,id,iroh_url,relay_url");
	// heartbeat and token
	const hb = await fetch(base + "/v1/servers/heartbeat", { method: "POST", headers: { authorization: `Bearer ${red.json.server_id}.${secretA}` }, body: JSON.stringify({ node_id: "n1", public_url: "https://x", version: "1" }) });
	eq("heartbeat", hb.status, 200);
	eq("heartbeat bad secret", (await fetch(base + "/v1/servers/heartbeat", { method: "POST", headers: { authorization: `Bearer ${red.json.server_id}.${secretB}` }, body: "{}" })).status, 401);
	const tk = await call("/v1/app/token", "POST", { server_id: red.json.server_id }, tok);
	eq("token", tk.status, 200);
	const [h, p, s] = tk.json.token.split(".");
	const jwk = (await call("/.well-known/console-keys", "GET")).json.keys[0];
	const key = await crypto.subtle.importKey("jwk", jwk, { name: "ECDSA", namedCurve: "P-256" }, false, ["verify"]);
	const raw = Uint8Array.from(atob(s.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
	eq("token verifies", await crypto.subtle.verify({ name: "ECDSA", hash: "SHA-256" }, key, raw, new TextEncoder().encode(h + "." + p)), true);
	eq("token server claim", JSON.parse(atob(p.replaceAll("-", "+").replaceAll("_", "/"))).server, red.json.server_id);
	eq("rename", (await call(`/v1/app/servers/${red.json.server_id}/rename`, "POST", { name: "Renamed" }, tok)).status, 200);
	eq("revoke", (await call(`/v1/app/servers/${red.json.server_id}/revoke`, "POST", {}, tok)).status, 200);
	eq("token needs a session", (await call("/v1/app/token", "POST", { server_id: red.json.server_id })).status, 401);
	eq("revoked server gets no token", (await call("/v1/app/token", "POST", { server_id: red.json.server_id }, tok)).status, 404);
	eq("revoked heartbeat", (await (await fetch(base + "/v1/servers/heartbeat", { method: "POST", headers: { authorization: `Bearer ${red.json.server_id}.${secretA}` }, body: "{}" })).json()).revoked, true);
	// Devices: list, name on sign-in, revoke one, revoke the rest.
	const d1 = await call("/v1/auth/login", "POST", { email, password: "hunter2hunter2", device_name: "Smoke Phone", platform: "android" });
	eq("device login", d1.status, 200);
	eq("device login returns device_id", typeof d1.json.device_id, "string");
	const devs = (await call("/v1/app/devices", "GET", undefined, d1.json.token)).json.devices;
	eq("devices listed", Array.isArray(devs) && devs.length >= 1, true);
	const mine = devs.find((d) => d.id === d1.json.device_id);
	eq("device named at sign-in", mine && mine.name === "Smoke Phone" && mine.platform === "android", true);
	eq("current device flagged", mine && mine.current === true, true);
	const renameUrl = `/v1/app/devices/${encodeURIComponent(d1.json.device_id)}/rename`;
	eq("rename device", (await call(renameUrl, "POST", { name: "Peter's phone" }, d1.json.token)).status, 200);
	eq("empty device name refused", (await call(renameUrl, "POST", { name: " " }, d1.json.token)).status, 400);
	const again = await call("/v1/auth/login", "POST", { email, password: "hunter2hunter2", device_name: "Smoke Phone", platform: "android", device_id: d1.json.device_id });
	eq("re-login keeps device id", again.json.device_id, d1.json.device_id);
	const kept = (await call("/v1/app/devices", "GET", undefined, again.json.token)).json.devices.filter((d) => d.id === d1.json.device_id);
	eq("one entry, name kept", kept.length === 1 && kept[0].name === "Peter's phone", true);
	eq("old sign-in of that device ended", (await call("/v1/me", "GET", undefined, d1.json.token)).status, 401);
	d1.json.token = again.json.token;
	const d2 = await call("/v1/auth/login", "POST", { email, password: "hunter2hunter2", device_name: "Smoke Desktop", platform: "desktop" });
	eq("second device login", d2.status, 200);
	eq("revoke other devices", (await call("/v1/app/devices/revoke-others", "POST", {}, d1.json.token)).status, 200);
	eq("revoked device is signed out", (await call("/v1/me", "GET", undefined, d2.json.token)).status, 401);
	eq("current device still signed in", (await call("/v1/me", "GET", undefined, d1.json.token)).status, 200);
	eq("revoke one device", (await call(`/v1/app/devices/${encodeURIComponent(d1.json.device_id)}/revoke`, "POST", {}, d1.json.token)).status, 200);
	eq("revoked-by-id device is signed out", (await call("/v1/me", "GET", undefined, d1.json.token)).status, 401);
	const l3 = await call("/v1/auth/login", "POST", { email, password: "hunter2hunter2" });
	eq("logout", (await call("/v1/auth/logout", "POST", {}, l3.json.token)).status, 200);
	eq("me after logout", (await call("/v1/me", "GET", undefined, l3.json.token)).status, 401);
	process.exit(0);
}
if (!base) throw new Error("usage: smoke.mjs <relay-url>");

const local = http.createServer((req, res) => {
	let body = "";
	req.on("data", (c) => (body += c));
	req.on("end", () => {
		res.setHeader("content-type", "application/json");
		res.end(JSON.stringify({ method: req.method, url: req.url, body, prefix: req.headers["x-forwarded-prefix"] }));
	});
});
const wss = new WebSocketServer({ server: local });
wss.on("connection", (s) => s.on("message", (m, bin) => s.send(m, { binary: bin })));
await new Promise((r) => local.listen(0, r));
const port = local.address().port;

// Enrolled registration setup: /register now requires a server credential.
var callRelay = async (path, method, body, token) => {
	const r = await fetch(base + path, { method, headers: { "content-type": "application/json", ...(token ? { authorization: "Bearer " + token } : {}) }, body: body && JSON.stringify(body) });
	return { status: r.status, json: await r.json().catch(() => ({})) };
};
var shaRelay = async (v) => Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(v))), (b) => b.toString(16).padStart(2, "0")).join("");
var emailR = `smoke-relay-${Date.now()}@example.com`;
await callRelay("/v1/auth/signup", "POST", { email: emailR, password: "hunter2hunter2", display_name: "Relay" });
var loginR = await callRelay("/v1/auth/login", "POST", { email: emailR, password: "hunter2hunter2" });
var codeR = (await callRelay("/v1/app/enroll-codes", "POST", {}, loginR.json.token)).json.code;
var secretR = "r".repeat(40);
var redR = await callRelay("/v1/enroll/code", "POST", { code: codeR, secret_hash: await shaRelay(secretR), machine_name: "relaybox", platform: "linux" });
var relayAuthHeaders = { authorization: `Bearer ${redR.json.account_id}.${redR.json.server_id}.${secretR}` };
var anonReg = await fetch(`${base}/register`, { method: "POST", body: "{}" });
var anonJson = await anonReg.json().catch(() => ({}));
if (anonReg.status !== 401) { console.error("FAIL anonymous /register refused", anonReg.status, anonJson); process.exit(1); }
console.log("ok   anonymous /register refused");
var regResp = await fetch(`${base}/register`, { method: "POST", body: "{}", headers: relayAuthHeaders });
if (regResp.status !== 200) { console.error("FAIL enrolled register", regResp.status, await regResp.text()); process.exit(1); }
var reg = await regResp.json();
reg.id = reg.name;
console.log("registered", reg.url);

const T = { REQ: 1, DATA: 2, END: 3, RES: 4, WS_OPEN: 5, WS_TEXT: 6, WS_BIN: 7, CLOSE: 8, RESET: 9 };
const frame = (type, sid, p = Buffer.alloc(0)) => {
	const b = Buffer.from(p);
	const out = Buffer.alloc(5 + b.length);
	out[0] = type; out.writeUInt32BE(sid, 1); b.copy(out, 5);
	return out;
};
const tunnel = new WebSocket(`${base.replace(/^http/, "ws")}/connect/${reg.id}`, { headers: { authorization: `Bearer ${reg.token}` } });
await new Promise((r, j) => { tunnel.on("open", r); tunnel.on("error", j); });
const streams = new Map(); // sid -> {req chunks | ws}
tunnel.on("message", (data) => {
	const buf = Buffer.from(data);
	const type = buf[0], sid = buf.readUInt32BE(1), payload = buf.subarray(5);
	if (type === T.REQ) {
		const { method, path, headers } = JSON.parse(payload);
		streams.set(sid, { method, path, headers: Object.fromEntries(headers), chunks: [] });
	} else if (type === T.DATA) streams.get(sid).chunks.push(payload);
	else if (type === T.END) {
		const s = streams.get(sid); streams.delete(sid);
		const r = http.request({ port, method: s.method, path: s.path, headers: { ...s.headers, host: `localhost:${port}` } }, (res) => {
			tunnel.send(frame(T.RES, sid, JSON.stringify({ status: res.statusCode, headers: Object.entries(res.headers).map(([k, v]) => [k, String(v)]) })));
			res.on("data", (c) => tunnel.send(frame(T.DATA, sid, c)));
			res.on("end", () => tunnel.send(frame(T.END, sid)));
		});
		r.end(Buffer.concat(s.chunks));
	} else if (type === T.WS_OPEN) {
		const { path } = JSON.parse(payload);
		const ws = new WebSocket(`ws://localhost:${port}${path}`);
		streams.set(sid, ws);
		ws.on("message", (m, bin) => tunnel.send(frame(bin ? T.WS_BIN : T.WS_TEXT, sid, m)));
		ws.on("close", (code, reason) => tunnel.send(frame(T.CLOSE, sid, JSON.stringify({ code, reason: reason.toString() }))));
	} else if (type === T.WS_TEXT || type === T.WS_BIN) {
		const ws = streams.get(sid);
		const send = () => ws.send(type === T.WS_TEXT ? payload.toString() : payload);
		ws.readyState === 1 ? send() : ws.once("open", send);
	} else if (type === T.CLOSE) streams.get(sid)?.close();
});

const TAG = "p-0123abcd";
const port_url = `${reg.url}/${TAG}`;
let fails = 0;
let named = null;
const check = (name, ok, extra = "") => { console.log(ok ? "PASS" : "FAIL", name, extra); if (!ok) fails++; };

let r = await fetch(`${port_url}/api/hello?x=1`);
let j = await r.json();
check("GET path+query", r.status === 200 && j.url === "/api/hello?x=1" && j.prefix === `/${reg.name}/${TAG}`, JSON.stringify(j));

const big = "x".repeat(900_000);
r = await fetch(`${port_url}/echo`, { method: "POST", body: big });
j = await r.json();
check("POST 900KB body", j.body.length === big.length && j.method === "POST");

const ws = new WebSocket(`${port_url.replace(/^http/, "ws")}/socket`);
await new Promise((res, rej) => { ws.on("open", res); ws.on("error", rej); });
const echoed = new Promise((res) => ws.once("message", (m) => res(m.toString())));
ws.send("hello");
check("websocket echo", (await echoed) === "hello");
ws.close();

r = await fetch(`${base}/no-such-tunnel/${TAG}/x`);
check("unknown tunnel -> 404", r.status === 404);

const bad = new WebSocket(`${base.replace(/^http/, "ws")}/connect/${reg.id}`, { headers: { authorization: "Bearer nope" } });
const code = await new Promise((res) => { bad.on("unexpected-response", (_q, s) => res(s.statusCode)); bad.on("open", () => res(101)); bad.on("error", () => {}); });
check("bad token rejected", code === 403, String(code));

r = await fetch(port_url, { redirect: "manual" });
check("no trailing slash redirects", r.status === 308);
r = await fetch(`${port_url}/`);
var cookie = (r.headers.get("set-cookie") ?? "").split(";")[0];
check("port URL sets the port cookie", cookie === `relay_port=${reg.name}/${TAG}`, cookie);
r = await fetch(`${base}/assets/app.js?v=2`, { headers: { cookie } });
j = await r.json();
check("absolute path follows the cookie", r.status === 200 && j.url === "/assets/app.js?v=2", JSON.stringify(j));
r = await fetch(`${base}/assets/app.js`);
check("absolute path without cookie -> 404", r.status === 404);
r = await fetch(`${reg.url}/api/hello`);
check("tunnel root without a port tag -> 404", r.status === 404);

tunnel.close();
await new Promise((r) => setTimeout(r, 1500));
r = await fetch(`${port_url}/x`);
check("offline -> 502", r.status === 502, String(r.status));

const mine = `smoke-${Math.random().toString(36).slice(2, 8)}`;
r = await fetch(`${base}/register`, { method: "POST", body: JSON.stringify({ name: mine }), headers: relayAuthHeaders });
j = await r.json();
check("custom name", r.status === 200 && j.url === `${base}/${mine}`, JSON.stringify(j));
r = await fetch(`${base}/register`, { method: "POST", body: JSON.stringify({ name: mine }), headers: relayAuthHeaders });
const again = await r.json();
check("own name again rotates the token", r.status === 200 && again.token !== j.token, String(r.status));
r = await fetch(`${base}/register`, { method: "POST", body: JSON.stringify({ name: "Bad Name!" }), headers: relayAuthHeaders });
check("invalid name -> 400", r.status === 400);
r = await fetch(`${base}/register`, { method: "POST", body: JSON.stringify({ name: "connect" }), headers: relayAuthHeaders });
check("reserved name -> 400", r.status === 400);
const post = (body, headers = relayAuthHeaders) => fetch(`${base}/register`, { method: "POST", body: JSON.stringify(body), headers }).then(async (x) => ({ status: x.status, json: await x.json() }));
const open = (name, token) => new Promise((res) => { const w = new WebSocket(`${base.replace(/^http/, "ws")}/connect/${name}`, { headers: { authorization: `Bearer ${token}` } }); w.on("open", () => res(w)); w.on("error", () => res(null)); });
const second = `second-${Math.random().toString(36).slice(2, 8)}`;
const s1 = await post({ name: second });
check("switch name", s1.status === 200);
check("old name freed", (await fetch(`${base}/${mine}/${TAG}/x`)).status === 404);
const same = await post({});
check("no name keeps the held one", same.json.name === second, JSON.stringify(same.json));
const live = await open(second, same.json.token);
check("rotated token connects", !!live);
const hanging = fetch(`${base}/${second}/${TAG}/slow`);
await new Promise((x) => setTimeout(x, 500));
const closed = new Promise((x) => live.once("close", () => x(true)));
const next = await open(second, same.json.token);
check("reconnect replaces the old socket", await closed);
check("request on the old socket fails", (await hanging).status === 502);
const sid = redR.json.server_id;
await callRelay(`/v1/app/servers/${sid}/revoke`, "POST", {}, loginR.json.token);
await new Promise((x) => setTimeout(x, 1000));
check("revoke takes the tunnel down", (await fetch(`${base}/${second}/${TAG}/x`)).status === 404);
check("revoked server cannot register", (await post({})).status === 401);
next?.terminate();
console.log(fails ? `${fails} failed` : "all passed");
process.exit(fails ? 1 : 0);
