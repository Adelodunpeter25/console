/**
 * The host page talks to its app over `window.ipc`, which only a native webview has. Here the
 * page sits in an iframe, so the same two calls go through postMessage with the parent.
 */
const BRIDGE = [
	"window.ipc={postMessage:function(raw){parent.postMessage({consoleMcp:raw},\"*\");}};",
	"window.addEventListener(\"message\",function(e){var d=e.data;",
	"if(e.source!==parent||!d||!d.consoleMcpRespond)return;",
	"var r=d.consoleMcpRespond;",
	"if(window.__consoleMcpHost)window.__consoleMcpHost.respond(r.id,r.ok,r.payload);});",
].join("");

/** The page with the bridge in front of its own scripts. */
export const withBridge = (page: string) =>
	page.replace(/<head>/i, `<head><script>${BRIDGE}` + "</" + "script>");

export const newNonce = () =>
	[...crypto.getRandomValues(new Uint8Array(16))].map((byte) => byte.toString(16).padStart(2, "0")).join("");
