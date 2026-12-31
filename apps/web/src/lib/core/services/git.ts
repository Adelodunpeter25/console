import type { Transport } from "$lib/core/transport.ts";
import { decode } from "$lib/core/types/common.ts";
import { GitBranchesResponseSchema, GitCommitFilesResponseSchema, GitCommitsResponseSchema, GitDiffResponseSchema, GitStatusSummarySchema } from "$lib/gen/console/v1/git_pb";
import { DiffLineKind } from "$lib/gen/console/v1/diff_pb";

export type Branch = { name: string; current: boolean; remote: boolean };

export type GitFileChange = {
	path: string;
	status: string;
	staged: boolean;
	additions?: number;
	deletions?: number;
	iconKey?: string;
};

export type GitStatus = {
	isRepository: boolean;
	clean: boolean;
	branch: string;
	files: GitFileChange[];
	totalFiles?: number;
	totalAdditions?: number;
	totalDeletions?: number;
};

export type Commit = { sha: string; shortSha: string; subject: string; author: string; date: string };

/** One server's git commands, as the changes surfaces use them. */
export class GitService {
	readonly #http: Transport;

	constructor(http: Transport) {
		this.#http = http;
	}

	async status(path: string, signal?: AbortSignal): Promise<GitStatus> {
		const data = await this.#http.data(`/api/git/status?${new URLSearchParams({ path })}`, { signal });
		const reply = decode(GitStatusSummarySchema, data);
		return {
			isRepository: reply.isGitRepository,
			clean: reply.clean,
			branch: reply.branch,
			files: reply.files.map((file) => ({
				path: file.path,
				status: file.status,
				staged: file.staged,
				additions: file.additions === undefined ? undefined : Number(file.additions),
				deletions: file.deletions === undefined ? undefined : Number(file.deletions),
				iconKey: file.iconKey || undefined,
			})),
			totalFiles: reply.totalFiles === undefined ? undefined : Number(reply.totalFiles),
			totalAdditions: reply.totalAdditions === undefined ? undefined : Number(reply.totalAdditions),
			totalDeletions: reply.totalDeletions === undefined ? undefined : Number(reply.totalDeletions),
		};
	}

	/** The server-parsed diff of one file, or the whole repo when `file` is left out. */
	async diff(
		path: string,
		options: { file?: string; commit?: string; signal?: AbortSignal } = {},
	): Promise<readonly { kind: "context" | "added" | "removed"; text: string; oldNo: number; newNo: number }[]> {
		const params = new URLSearchParams({ repoPath: path });
		if (options.file) params.set("path", options.file);
		if (options.commit) params.set("commit", options.commit);
		const data = await this.#http.data(`/api/git/diff?${params}`, { signal: options.signal });
		const reply = decode(GitDiffResponseSchema, data);
		const parsed = reply.parsedDiff;
		if (!parsed) return [];
		return parsed.lines.map((line) => ({
			kind: line.kind === DiffLineKind.ADDED ? ("added" as const) : line.kind === DiffLineKind.REMOVED ? ("removed" as const) : ("context" as const),
			text: line.text,
			oldNo: Number(line.oldNo),
			newNo: Number(line.newNo),
		}));
	}

	async commits(
		path: string,
		options: { before?: string; limit?: number; query?: string; signal?: AbortSignal } = {},
	): Promise<{ commits: Commit[]; hasMore: boolean; next?: string }> {
		const params = new URLSearchParams({ path });
		if (options.before) params.set("before", options.before);
		if (options.limit) params.set("limit", String(options.limit));
		if (options.query) params.set("q", options.query);
		const data = await this.#http.data(`/api/git/log?${params}`, { signal: options.signal });
		const reply = decode(GitCommitsResponseSchema, data);
		return {
			commits: reply.commits.map(({ sha, shortSha, subject, author, date }) => ({ sha, shortSha, subject, author, date })),
			hasMore: reply.hasMore,
			next: reply.nextCursor || undefined,
		};
	}

	async commitFiles(path: string, sha: string, signal?: AbortSignal): Promise<GitFileChange[]> {
		const data = await this.#http.data(`/api/git/commit-files?${new URLSearchParams({ path, commit: sha })}`, { signal });
		const reply = decode(GitCommitFilesResponseSchema, data);
		return reply.files.map((file) => ({
			path: file.path,
			status: file.status,
			staged: file.staged,
			additions: file.additions === undefined ? undefined : Number(file.additions),
			deletions: file.deletions === undefined ? undefined : Number(file.deletions),
			iconKey: file.iconKey || undefined,
		}));
	}

	async branches(path: string, signal?: AbortSignal): Promise<{ isRepository: boolean; branches: Branch[] }> {
		const data = await this.#http.data(`/api/git/branches?path=${encodeURIComponent(path)}`, { signal });
		const reply = decode(GitBranchesResponseSchema, data);
		return {
			isRepository: reply.isGitRepository,
			branches: reply.branches.map(({ name, current, remote }) => ({ name, current, remote })),
		};
	}

	async checkout(path: string, branch: string) {
		await this.#http.envelope("/api/git/checkout", { method: "POST", body: { path, branch } });
	}
}
