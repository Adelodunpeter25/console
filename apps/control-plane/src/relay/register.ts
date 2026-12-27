import { authenticateServer, serverCredentialsRequired } from "../account/server_auth.ts";
import { account } from "../account/stubs.ts";
import { base64Url, sha256Hex } from "../crypto.ts";
import { fail, ok, readJson } from "../http.ts";
import { generateName, validName } from "./names.ts";
import { tunnel } from "./tunnels.ts";

const MIDDLE_EAST = ["AE", "SA", "QA", "KW", "BH", "OM", "IL", "JO", "TR", "IQ", "IR"];

// A tunnel's Durable Object is created once, wherever it is first used, and never
// moves. Hinting the caller's region at registration puts it near the console
// server, which is where every request has to end up.
function hintFor(
	cf: IncomingRequestCfProperties | undefined,
): DurableObjectLocationHint | undefined {
	const lon = Number(cf?.longitude ?? NaN);
	switch (cf?.continent) {
		case "AF":
			return "afr";
		case "SA":
			return "sam";
		case "OC":
			return "oc";
		case "AS":
			return cf.country && MIDDLE_EAST.includes(cf.country) ? "me" : "apac";
		case "EU":
			return lon > 20 ? "eeur" : "weur";
		case "NA":
			return lon < -100 ? "wnam" : "enam";
	}
	return undefined;
}

export async function register(request: Request, origin: string): Promise<Response> {
	// Only an enrolled server may claim a name, authenticated by its server
	// secret. The name then belongs to that server until it releases it.
	const auth = await authenticateServer(request);
	if (!auth) return serverCredentialsRequired();

	const { name: asked } = await readJson(request);
	const want = typeof asked === "string" ? asked.trim().toLowerCase() : undefined;
	if (want !== undefined && !validName(want))
		return fail(400, "invalid_name", "Use 3-32 lowercase letters, digits or dashes.");

	const hint = hintFor((request as Request & { cf?: IncomingRequestCfProperties }).cf);
	const token = base64Url(crypto.getRandomValues(new Uint8Array(32)));
	const tokenHash = await sha256Hex(token);

	// A server asking again for its own name has lost the token, so it gets a new one.
	const held = auth.relayName;
	const claim = (name: string) => tunnel(name, hint).claim(tokenHash, auth.serverId, name === held);

	let name = want ?? (validName(held) ? held : undefined);
	if (name !== undefined) {
		if (!(await claim(name))) return fail(409, "name_taken", "That name is taken.");
	} else {
		for (let i = 0; i < 8 && name === undefined; i++) {
			const candidate = generateName();
			if (await claim(candidate)) name = candidate;
		}
		if (name === undefined) return fail(503, "no_name", "Could not allocate a name, retry.");
	}

	if (name !== held) {
		if (held) await tunnel(held).release(auth.serverId);
		await account(auth.accountId).bindRelay(auth.serverId, name);
	}
	return ok({ name, token, url: `${origin}/${name}`, hint });
}
