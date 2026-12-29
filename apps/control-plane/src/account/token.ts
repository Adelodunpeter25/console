import { base64Url } from "../crypto.ts";
import type { PublicKey } from "./directory.ts";
import { directory } from "./stubs.ts";

// The key pair never rotates, so each isolate asks the Directory once. Only the
// resolved value is cached: a promise cannot be awaited across requests.
let cached: { pub: PublicKey; key: CryptoKey } | undefined;

async function signingKey() {
	if (cached) return cached;
	const { pub, priv } = await directory().signingKeys();
	const key = await crypto.subtle.importKey(
		"jwk",
		priv,
		{ name: "ECDSA", namedCurve: "P-256" },
		false,
		["sign"],
	);
	return (cached = { pub, key });
}

export const publicKeys = async () => ({ keys: [(await signingKey()).pub] });

/** Signs claims as a compact ES256 token: header.payload.signature. */
export async function sign(claims: Record<string, unknown>): Promise<string> {
	const { pub, key } = await signingKey();
	const head = base64Url(JSON.stringify({ alg: "ES256", typ: "JWT", kid: pub.kid }));
	const body = base64Url(JSON.stringify({ v: 1, iss: "console-control-plane", ...claims }));
	const signature = await crypto.subtle.sign(
		{ name: "ECDSA", hash: "SHA-256" },
		key,
		new TextEncoder().encode(`${head}.${body}`),
	);
	return `${head}.${body}.${base64Url(signature)}`;
}
