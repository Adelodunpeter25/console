import { joinPathLexical } from "$lib/shared/path.ts";

/** Whether a link should open in the browser. */
export const isHttpUrl = (link: string) => /^\s*https?:\/\//i.test(link);

export const isWebUrl = (link: string) => /^\s*(?:https?|wss?):\/\//i.test(link);

/** False for a web address whose host cannot exist, such as the abbreviated `https://p-…`. */
export function hasValidWebHost(link: string): boolean {
	if (!isWebUrl(link)) return true;
	const rest = link.trim().split("://").slice(1).join("://");
	const authority = rest.split(/[/?#]/)[0].split("@").at(-1) ?? "";
	if (authority.startsWith("[")) return authority.includes("]");
	const host = authority.split(":")[0].replace(/\.$/, "");
	return host
		.split(".")
		.every((label) => /^(?:[\w-]|(?![\s\u2024-\u2026])[^\x00-\x7f])+$/u.test(label));
}

const fileExtension = (path: string) => {
	const file = path.split(/[/\\]/).at(-1) ?? path;
	const dot = file.lastIndexOf(".");
	return dot < 0 ? "" : file.slice(dot + 1);
};

export const isHtmlLink = (link: string) =>
	/^html?$/i.test(fileExtension(stripLineSuffix(link.trim())));

const KNOWN_BARE_NAMES =
	/^(?:makefile|dockerfile|justfile|licen[sc]e|gemfile|rakefile|procfile|brewfile|vagrantfile|codeowners)$/i;

/** An extensionless name common enough to treat as a file when it stands alone. */
export const isKnownBareName = (name: string) =>
	KNOWN_BARE_NAMES.test(stripLineSuffix(name.trim()));

/** True for `api.example.com/v1/Thing.Info`, but not for `docs/v1.2/guide.md` or `.github/ci.yml`. */
function hasAuthorityPrefix(link: string): boolean {
	const slash = link.indexOf("/");
	if (slash <= 0 || slash === link.length - 1) return false;
	const authority = link.slice(0, slash);
	if (authority.startsWith("[")) return authority.includes("]");
	const host = authority.replace(/:\d+$/, "").split("@").at(-1) ?? "";
	if (!host || host.startsWith(".")) return false;
	return (host.includes(".") || /^\d+$/.test(host)) && /(?:^|\.)[A-Za-z0-9]+$/.test(host);
}

/** A Windows drive (`C:\…`) and a line suffix (`foo.rs:12`) are not schemes. */
const hasUriScheme = (link: string) => /^[A-Za-z]{2,}:(?!\d)/.test(link);

/** Whether a link should open as a workspace file instead of a browser URL. */
export function isFileLink(raw: string): boolean {
	const link = raw.trim();
	if (!link || isWebUrl(link)) return false;
	if (link.startsWith("file://") || isKnownBareName(link)) return true;
	if (hasAuthorityPrefix(link) || hasUriScheme(link)) return false;
	const path = stripLineSuffix(link);
	const extension = fileExtension(path);
	// A bare `pr.diff` is usually a dotted symbol name in agent output.
	if (!/[/\\]/.test(path) && /^(?:diff|patch)$/i.test(extension)) return false;
	return /^(?=.*[A-Za-z])[A-Za-z0-9]{1,10}$/.test(extension);
}

/** `foo.ts:12:3` -> `foo.ts`. */
export const stripLineSuffix = (link: string) => link.replace(/(?::\d+){1,2}$/, "").trimEnd();

/** The 1-based line in a trailing `:line` or `:line:col`. */
export function parseLineSuffix(link: string): number | undefined {
	const trimmed = link.trim();
	const match = /^:(\d+)/.exec(trimmed.slice(stripLineSuffix(trimmed).length));
	const line = match ? Number(match[1]) : 0;
	return line > 0 && line <= 0xffffffff ? line : undefined;
}

/** Resolves a file link against the chat's folder, then the project's. `~/` paths pass through. */
export function resolveFileLink(link: string, cwd?: string, projectPath?: string): string {
	let raw = link.trim();
	if (raw.startsWith("file://")) raw = raw.replace(/^(?:file:\/\/)+/, "").replace(/^localhost/, "");
	const path = percentDecode(stripLineSuffix(raw).trim());
	if (path.startsWith("~/") || /^[/\\]/.test(path)) return path;
	const relative = path.replace(/^\.\//, "");
	const base = cwd || projectPath;
	return base ? joinPathLexical(base, relative) : relative;
}

function percentDecode(text: string): string {
	try {
		return decodeURIComponent(text);
	} catch {
		return text;
	}
}

/** A link that is only a file name, which callers look up in the project instead. */
export function isBareFileName(link: string): boolean {
	const name = stripLineSuffix(link.trim());
	return (
		!!name && !/[/\\]/.test(name) && !name.startsWith("~") && !link.trim().startsWith("file://")
	);
}

/** Of several files that share a name, the one closest to `cwd`; ties go to the shallower path. */
export function closestMatch(
	cwd: string | undefined,
	candidates: readonly string[],
): string | undefined {
	const parts = (path: string) => path.split("/").filter(Boolean);
	const home = parts(cwd ?? "");
	const ranked = candidates.map((path) => {
		const own = parts(path);
		const split = own.findIndex((part, index) => part !== home[index]);
		return { path, depth: own.length, shared: split < 0 ? own.length : split };
	});
	ranked.sort(
		(a, b) =>
			b.shared - a.shared || a.depth - b.depth || (a.path < b.path ? -1 : a.path > b.path ? 1 : 0),
	);
	return ranked[0]?.path;
}
