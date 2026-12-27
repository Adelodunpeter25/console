import { env } from "cloudflare:workers";
import { account } from "../account/stubs.ts";
import type { Tunnel } from "./tunnel.ts";

const tunnels = env.TUNNEL as DurableObjectNamespace<Tunnel>;

export const tunnel = (name: string, locationHint?: DurableObjectLocationHint) =>
	tunnels.get(tunnels.idFromName(name), locationHint ? { locationHint } : undefined);

/** Takes a server's tunnel offline and frees the name. */
export async function releaseName(
	accountId: string,
	serverId: string,
	name: string,
): Promise<void> {
	await tunnel(name).release(serverId);
	await account(accountId).bindRelay(serverId, "");
}
