import { utf8Length } from "./text.ts";

/** Last path component, handling both separator styles. */
export const baseName = (path: string) => path.split(/[/\\]/).at(-1) ?? path;

/** Parent directory, or "" for a bare filename. */
export function parentDir(path: string): string {
	const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
	return cut < 0 ? "" : path.slice(0, cut);
}

/** Shortens a long parent dir to the trailing segments that tell same-name files apart. */
export function shortParentDir(path: string, keepSegments = 3, maxLength = 28): string {
	const parent = parentDir(path);
	const keep = Math.max(keepSegments, 1);
	const segments = parent.split(/[/\\]/).filter(Boolean);
	if (segments.length <= keep || utf8Length(parent) <= maxLength) {
		return parent.replaceAll("\\", "/");
	}
	return `…/${segments.slice(-keep).join("/")}`;
}

/** Joins `base` and `relative`, resolving `.` and `..` without a filesystem. */
export function joinPathLexical(base: string, relative: string): string {
	const parts = base.replace(/\/+$/, "").split("/");
	for (const segment of relative.split("/")) {
		if (segment === "..") parts.pop();
		else if (segment && segment !== ".") parts.push(segment);
	}
	return parts.join("/");
}

/** "/Users/foo/my-project" -> "My-project". */
export function formatFolderDisplayName(path: string): string {
	const name = path.split(/[/\\]/).filter(Boolean).at(-1) ?? "Workspace";
	return name.replace(/^[a-z]/, (first) => first.toUpperCase());
}
