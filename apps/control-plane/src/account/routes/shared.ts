import { fail } from "../../http.ts";

export const MINUTE = 60_000;
export const HOUR = 3600_000;

export const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
export const normEmail = (s: string) => s.trim().toLowerCase();
export const clientIp = (r: Request) => r.headers.get("cf-connecting-ip") ?? "unknown";

export const limited = (what: string) =>
	fail(429, "rate_limited", `Too many ${what}. Try again later.`);
export const notFound = (what: string) => fail(404, "not_found", `No such ${what}.`);
export const invalidName = () => fail(400, "invalid_name", "Enter a name (up to 80 characters).");
