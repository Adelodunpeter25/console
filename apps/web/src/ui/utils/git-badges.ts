// The git badges beside file names. The rules are a port of the shared
// desktop/mobile ones (console-shared's git_badges), so a folder cannot be
// green on the desktop and grey here.

export type GitBadge = "untracked" | "added" | "renamed" | "modified" | "deleted" | "conflict";

/** Stronger badges replace weaker ones; the desktop's enum order. */
const rank: Record<GitBadge, number> = {
	untracked: 0,
	added: 1,
	renamed: 2,
	modified: 3,
	deleted: 4,
	conflict: 5,
};

/** The letter drawn beside the file. */
export const badgeLabel: Record<GitBadge, string> = {
	untracked: "?",
	added: "A",
	renamed: "R",
	modified: "M",
	deleted: "D",
	conflict: "!",
};

/** The theme variable the desktop paints the badge's role in. */
export const badgeColor: Record<GitBadge, string> = {
	untracked: "var(--success)",
	added: "var(--success)",
	renamed: "var(--text-tertiary)",
	modified: "var(--warning)",
	deleted: "var(--danger)",
	conflict: "var(--danger)",
};

/** The server reports an untracked file as `A`; `?` is git's own code. */
export function badgeForCode(code: string): GitBadge | undefined {
	switch (code) {
		case "?":
			return "untracked";
		case "A":
			return "added";
		case "R":
		case "C":
			return "renamed";
		case "M":
			return "modified";
		case "D":
			return "deleted";
		case "U":
			return "conflict";
		default:
			return undefined;
	}
}

/** A badge per path, with every changed file's ancestors carrying the strongest badge beneath them. */
export function aggregateGitBadges(files: readonly { path: string; status: string }[]): Map<string, GitBadge> {
	const badges = new Map<string, GitBadge>();
	for (const file of files) {
		const badge = badgeForCode(file.status);
		if (!badge) continue;
		raise(badges, file.path, badge);
		const parts = file.path.split("/");
		parts.pop(); // the file itself is already raised
		while (parts.length > 0) {
			const ancestor = parts.join("/");
			if (ancestor === "") break; // the filesystem root, as the desktop stops at
			const existing = badges.get(ancestor);
			if (existing !== undefined) {
				if (rank[existing] >= rank[badge]) break;
				badges.set(ancestor, badge);
			} else {
				badges.set(ancestor, badge);
			}
			parts.pop();
		}
	}
	return badges;
}

function raise(badges: Map<string, GitBadge>, path: string, badge: GitBadge) {
	const existing = badges.get(path);
	if (existing === undefined || rank[badge] > rank[existing]) badges.set(path, badge);
}
