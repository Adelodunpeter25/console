export const fail = (status: number, code: string, message: string) =>
	Response.json({ error: { code, message } }, { status, headers: { "cache-control": "no-store" } });

export const ok = (body: unknown, status = 200) =>
	Response.json(body, { status, headers: { "cache-control": "no-store" } });

export async function readJson(request: Request): Promise<Record<string, unknown>> {
	try {
		const body = await request.json();
		return body && typeof body === "object" ? (body as Record<string, unknown>) : {};
	} catch {
		return {};
	}
}

export const str = (v: unknown) => (typeof v === "string" ? v : "");

/** The trimmed name in ${field}, or undefined when it is empty or too long. */
export async function readName(request: Request, field = "name"): Promise<string | undefined> {
	const name = str((await readJson(request))[field]).trim();
	return name && name.length <= 80 ? name : undefined;
}

export const bearer = (request: Request) =>
	/^Bearer\s+(\S+)$/i.exec(request.headers.get("authorization") ?? "")?.[1] ?? "";
