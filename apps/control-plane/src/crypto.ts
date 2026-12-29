export const hex = (bytes: ArrayBuffer | Uint8Array) =>
	Array.from(new Uint8Array(bytes), (b) => b.toString(16).padStart(2, "0")).join("");

export const sha256Hex = async (s: string) =>
	hex(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s)));

export const randomToken = (bytes = 32) => hex(crypto.getRandomValues(new Uint8Array(bytes)));

export const randomInt = (below: number) => crypto.getRandomValues(new Uint32Array(1))[0]! % below;

export const checkCode = () => String(randomInt(10000)).padStart(4, "0");

/** Decodes standard base64 (as sent by the Go server) into bytes. */
export function decodeBase64(s: string): Uint8Array {
	try {
		return Uint8Array.from(atob(s), (c) => c.charCodeAt(0));
	} catch {
		return new Uint8Array(0);
	}
}

export function base64Url(data: ArrayBuffer | Uint8Array | string): string {
	const bytes = typeof data === "string" ? new TextEncoder().encode(data) : new Uint8Array(data);
	return btoa(String.fromCharCode(...bytes))
		.replaceAll("+", "-")
		.replaceAll("/", "_")
		.replaceAll("=", "");
}
