// Delivers a data message through FCM's HTTP v1 API. The payload is already
// encrypted for the phone, so nothing here can read it.
export type FcmConfig = {
	FCM_PROJECT_ID?: string;
	FCM_CLIENT_EMAIL?: string;
	FCM_PRIVATE_KEY?: string;
};

let cached: { token: string; expires: number } | undefined;

const b64url = (data: ArrayBuffer | string) =>
	btoa(typeof data === "string" ? data : String.fromCharCode(...new Uint8Array(data)))
		.replace(/\+/g, "-")
		.replace(/\//g, "_")
		.replace(/=+$/, "");

async function accessToken(email: string, pem: string): Promise<string> {
	if (cached && cached.expires > Date.now()) return cached.token;
	const der = Uint8Array.from(atob(pem.replace(/-----[^-]+-----|\\n|\s/g, "")), (c) =>
		c.charCodeAt(0),
	);
	const key = await crypto.subtle.importKey(
		"pkcs8",
		der,
		{ name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" },
		false,
		["sign"],
	);
	const now = Math.floor(Date.now() / 1000);
	const unsigned = `${b64url(JSON.stringify({ alg: "RS256", typ: "JWT" }))}.${b64url(
		JSON.stringify({
			iss: email,
			scope: "https://www.googleapis.com/auth/firebase.messaging",
			aud: "https://oauth2.googleapis.com/token",
			iat: now,
			exp: now + 3600,
		}),
	)}`;
	const signature = await crypto.subtle.sign(
		"RSASSA-PKCS1-v1_5",
		key,
		new TextEncoder().encode(unsigned),
	);
	const res = await fetch("https://oauth2.googleapis.com/token", {
		method: "POST",
		body: new URLSearchParams({
			grant_type: "urn:ietf:params:oauth:grant-type:jwt-bearer",
			assertion: `${unsigned}.${b64url(signature)}`,
		}),
	});
	if (!res.ok) throw new Error(`google token: ${res.status}`);
	const body = (await res.json()) as { access_token: string };
	cached = { token: body.access_token, expires: Date.now() + 50 * 60_000 };
	return body.access_token;
}

/** "gone" means the phone's token is dead and should be forgotten. */
export async function sendFcm(
	config: FcmConfig,
	token: string,
	data: Record<string, string>,
	silent: boolean,
): Promise<"sent" | "gone" | "failed"> {
	const { FCM_PROJECT_ID, FCM_CLIENT_EMAIL, FCM_PRIVATE_KEY } = config;
	if (!FCM_PROJECT_ID || !FCM_CLIENT_EMAIL || !FCM_PRIVATE_KEY) return "failed";
	const res = await fetch(`https://fcm.googleapis.com/v1/projects/${FCM_PROJECT_ID}/messages:send`, {
		method: "POST",
		headers: {
			authorization: `Bearer ${await accessToken(FCM_CLIENT_EMAIL, FCM_PRIVATE_KEY)}`,
			"content-type": "application/json",
		},
		body: JSON.stringify({
			message: { token, data, android: { priority: silent ? "NORMAL" : "HIGH", ttl: "3600s" } },
		}),
	});
	if (res.ok) return "sent";
	const text = await res.text();
	console.error("fcm", res.status, text.slice(0, 300));
	return text.includes("UNREGISTERED") ? "gone" : "failed";
}
