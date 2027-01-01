import { fail, ok } from "../../http.ts";
import { authed, signInRequired } from "../session.ts";
import { publicKeys } from "../token.ts";
import { login, logout, me, signup } from "./auth.ts";
import { deviceRoute, listDevices, revokeOtherDevices } from "./devices.ts";
import { createCode, enrollRedeem, enrollRequest, enrollStatus } from "./enroll.ts";
import { listPrompts, syncPrompts } from "./prompts.ts";
import { sendPush, setPushToken } from "./push.ts";
import { serveShare } from "./shares.ts";
import { dismissSkillImport, listSkills, skillRoute, syncSkills } from "./skills.ts";
import {
	enrollments,
	heartbeat,
	listServerAddresses,
	listServers,
	overview,
	serverAccessToken,
	serverRoute,
	shareArtifact,
	unshareArtifact,
} from "./servers.ts";

const PUBLIC: Record<string, (request: Request) => Promise<Response>> = {
	"POST /v1/auth/signup": signup,
	"POST /v1/auth/login": login,
	"POST /v1/auth/logout": logout,
	"GET /v1/me": me,
	"PATCH /v1/me": me,
	"DELETE /v1/me": me,
	"POST /v1/enroll/request": enrollRequest,
	"GET /v1/enroll/status": enrollStatus,
	"POST /v1/enroll/code": enrollRedeem,
	"POST /v1/servers/heartbeat": heartbeat,
	"POST /v1/servers/artifacts/share": shareArtifact,
	"POST /v1/servers/artifacts/unshare": unshareArtifact,
	"POST /v1/servers/push": sendPush,
	"POST /v1/servers/skills/sync": syncSkills,
	"POST /v1/servers/prompts/sync": syncPrompts,
	"POST /v1/app/token": serverAccessToken,
};

const noRoute = () => fail(404, "not_found", "No such route.");

async function appRoute(request: Request, path: string): Promise<Response> {
	const a = await authed(request);
	if (!a) return signInRequired();
	const { accountId, sessionId } = a;

	switch (`${request.method} ${path}`) {
		case "POST /v1/app/push-token":
			return setPushToken(request, accountId, sessionId);
		case "GET /v1/app/skills":
			return listSkills(accountId);
		case "POST /v1/app/skills/import/dismiss":
			return dismissSkillImport(accountId);
		case "GET /v1/app/prompts":
			return listPrompts(accountId);
		case "GET /v1/app/devices":
			return listDevices(accountId, sessionId);
		case "POST /v1/app/devices/revoke-others":
			return revokeOtherDevices(accountId, sessionId);
		case "GET /v1/app/overview":
			return overview(accountId, sessionId);
		case "GET /v1/app/servers":
			return listServers(accountId);
		case "GET /v1/app/server-addresses":
			return listServerAddresses(accountId, sessionId, new URL(request.url).searchParams.get("tokens") === "1");
		case "POST /v1/app/enroll-codes":
			return createCode(accountId);
	}

	const device = /^\/v1\/app\/devices\/([^/]+)\/(rename|revoke)$/.exec(path);
	if (device && request.method === "POST")
		return deviceRoute(request, accountId, decodeURIComponent(device[1]!), device[2]!);

	const skill = /^\/v1\/app\/skills\/([a-z0-9-]+)\/delete$/.exec(path);
	if (skill && request.method === "POST") return skillRoute(accountId, skill[1]!);

	const server = /^\/v1\/app\/servers\/([0-9a-f]+)(?:\/(rename|revoke))?$/.exec(path);
	if (server) return (await serverRoute(request, accountId, server[1]!, server[2])) ?? noRoute();

	const enrollment = /^\/v1\/app\/enrollments(?:\/([0-9a-f]{8})\/(approve|reject))?$/.exec(path);
	if (enrollment)
		return (await enrollments(request, accountId, enrollment[1], enrollment[2])) ?? noRoute();

	return noRoute();
}

export async function handleAccount(request: Request): Promise<Response | undefined> {
	const { pathname } = new URL(request.url);
	if (pathname === "/.well-known/console-keys" && request.method === "GET") {
		const res = ok(await publicKeys());
		res.headers.set("cache-control", "public, max-age=300");
		return res;
	}
	if (!pathname.startsWith("/v1/")) {
		const share = /^\/s\/([0-9a-f]{32})$/.exec(pathname);
		if (share && request.method === "GET") return serveShare(share[1]!);
		return undefined;
	}
	const route = PUBLIC[`${request.method} ${pathname}`];
	if (route) return route(request);
	return pathname.startsWith("/v1/app/") ? appRoute(request, pathname) : noRoute();
}
