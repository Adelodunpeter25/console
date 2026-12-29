import { errorText } from "$lib/core/errors.ts";
import type { SessionService } from "$lib/core/services/session.ts";
import { derived, type Readable, Store } from "$lib/core/store.ts";
import type { Project } from "$lib/core/types/project.ts";
import {
	isSnoozed,
	type SessionHeader,
	type SessionListItem,
	sessionSortTime,
} from "$lib/core/types/session.ts";
import {
	groupByProject,
	partitionSessions,
	type ReadAction,
	type RowActivity,
	type RowStatus,
	readAction,
	resolveRowStatus,
	rowActivity,
	titleIsPending,
} from "$lib/shared/session-groups.ts";

/** One chat in the sidebar. */
export type SessionRow = {
	session: SessionListItem;
	status: RowStatus;
	/** Set while the chat runs or waits, for a running clock. */
	activity?: RowActivity;
	/** The server is still thinking of a name. */
	titlePending: boolean;
	readAction?: ReadAction;
	/** An unsent message waits in the chat. */
	hasDraft: boolean;
	/** An automation is set to run in the chat. */
	hasAutomation: boolean;
	/** A webhook subscription feeds the chat. */
	hasWebhook: boolean;
	/** The name of the project the chat belongs to, or "No Project". */
	project: string;
};

export type SidebarSection = {
	kind: "pinned" | "project" | "snoozed" | "settled";
	/** Stable, so a UI can remember what the user folded. */
	key: string;
	label: string;
	rows: SessionRow[];
	/** Folded until the user opens it. */
	collapsed: boolean;
};

export type SidebarModel = {
	sections: SidebarSection[];
	projects: readonly Project[];
	/** The first list has not arrived yet. */
	loading: boolean;
	/** The server has more chats than it listed. */
	hasMore: boolean;
};

/** What an open chat knows about its run before the server's own status arrives. */
export type LocalActivity = { runningSince?: number; waiting: boolean };

type State = {
	items: readonly SessionListItem[];
	projects: readonly Project[];
	loading: boolean;
	hasMore: boolean;
	drafts: ReadonlySet<string>;
	automations: ReadonlySet<string>;
	webhooks: ReadonlySet<string>;
	local: ReadonlyMap<string, LocalActivity>;
};

/** One server's chats and projects, grouped for the sidebar. */
export class Sessions implements Readable<SidebarModel> {
	readonly #service: SessionService;
	readonly #fail: (message: string) => void;
	readonly #state = new Store<State>({
		items: [],
		projects: [],
		loading: true,
		hasMore: false,
		drafts: new Set(),
		automations: new Set(),
		webhooks: new Set(),
		local: new Map(),
	});
	/** Wakes when the next snooze ends, which no event announces. */
	readonly #clock = new Store(0);
	#snoozeTimer?: ReturnType<typeof setTimeout>;
	readonly #sidebar: Readable<SidebarModel>;

	constructor(service: SessionService, fail: (message: string) => void) {
		this.#service = service;
		this.#fail = fail;
		this.#sidebar = derived([this.#state, this.#clock], () => sidebarModel(this.#state.get(), ""));
	}

	get = () => this.#sidebar.get();

	subscribe = (run: (model: SidebarModel) => void) => this.#sidebar.subscribe(run);

	/** The sidebar with only the chats whose title holds `query`. */
	search = (query: string): SidebarModel => sidebarModel(this.#state.get(), query);

	get items(): readonly SessionListItem[] {
		return this.#state.get().items;
	}

	get projects(): readonly Project[] {
		return this.#state.get().projects;
	}

	find = (id: string) => this.items.find((item) => item.id === id);

	setList(items: readonly SessionListItem[], hasMore: boolean) {
		const live = items.filter((item) => item.deletedAt === undefined);
		this.#setItems(live, { hasMore, loading: false });
	}

	setProjects = (projects: readonly Project[]) => this.#set({ projects });

	setDrafts = (ids: Iterable<string>) => this.#set({ drafts: new Set(ids) });

	setAutomations = (ids: Iterable<string>) => this.#set({ automations: new Set(ids) });

	setWebhooks = (ids: Iterable<string>) => this.#set({ webhooks: new Set(ids) });

	setLocal(id: string, activity: LocalActivity | undefined) {
		const local = new Map(this.#state.get().local);
		if (activity) local.set(id, activity);
		else local.delete(id);
		this.#set({ local });
	}

	/** Takes a changed chat. False when what is shown is newer, from a request that was faster. */
	upsert(item: SessionListItem | SessionHeader): boolean {
		const current = this.find(item.id);
		if (current && current.updatedAt > item.updatedAt) return false;
		const others = this.items.filter(({ id }) => id !== item.id);
		this.#setItems(item.deletedAt === undefined ? [...others, item] : others);
		return true;
	}

	/** Changes fields at once, before the server confirms them. */
	patch(id: string, change: Partial<SessionListItem>) {
		this.#setItems(this.items.map((item) => (item.id === id ? { ...item, ...change } : item)));
	}

	remove(id: string) {
		this.#setItems(this.items.filter((item) => item.id !== id));
	}

	settle = (id: string) =>
		this.#change(
			id,
			{ settledAt: Date.now(), pinnedAt: undefined, snoozedUntil: undefined },
			"settle",
			() => this.#service.settle(id),
		);

	unsettle = (id: string) =>
		this.#change(id, { settledAt: undefined }, "unsettle", () => this.#service.unsettle(id));

	/** `until` is an absolute time in milliseconds. */
	snooze = (id: string, until: number) =>
		this.#change(id, { snoozedUntil: until }, "snooze", () => this.#service.snooze(id, until));

	unsnooze = (id: string) =>
		this.#change(id, { snoozedUntil: undefined }, "unsnooze", () => this.#service.unsnooze(id));

	pin = (id: string, pinned: boolean) =>
		this.#change(id, { pinnedAt: pinned ? Date.now() : undefined }, pinned ? "pin" : "unpin", () =>
			this.#service.update(id, { pinned }),
		);

	rename = (id: string, title: string) =>
		this.#change(id, { title: title.trim(), titlePending: false }, "rename", () =>
			this.#service.update(id, { title: title.trim() }),
		);

	markRead = (id: string) =>
		this.#change(id, { unread: false, rowStatus: "done" }, "mark as read", () =>
			this.#service.markRead(id),
		);

	markUnread = (id: string) =>
		this.#change(id, { unread: true, rowStatus: "unread" }, "mark as unread", () =>
			this.#service.markUnread(id),
		);

	/** Moves the chat to the trash. */
	delete = (id: string) =>
		this.#change(id, { deletedAt: Date.now() }, "delete", () => this.#service.delete(id));

	dispose() {
		clearTimeout(this.#snoozeTimer);
	}

	/** Shows a change at once and takes it back when the server refuses. */
	async #change(
		id: string,
		change: Partial<SessionListItem>,
		verb: string,
		request: () => Promise<SessionHeader | undefined | void>,
	): Promise<boolean> {
		const before = this.find(id);
		if (change.deletedAt !== undefined) this.remove(id);
		else this.patch(id, change);
		try {
			const header = await request();
			if (header) this.upsert(header);
			return true;
		} catch (error) {
			const shown = this.find(id);
			if (before && !shown) this.#setItems([...this.items, before]);
			else if (before) {
				// Only the refused fields go back; an event may have changed others since.
				const fields = Object.keys(change) as (keyof SessionListItem)[];
				this.patch(id, Object.fromEntries(fields.map((field) => [field, before[field]])));
			}
			this.#fail(`Unable to ${verb} the session: ${errorText(error)}`);
			return false;
		}
	}

	#set(change: Partial<State>) {
		this.#state.update((state) => ({ ...state, ...change }));
	}

	#setItems(items: readonly SessionListItem[], change: Partial<State> = {}) {
		this.#set({ ...change, items: items.toSorted(byRank) });
		clearTimeout(this.#snoozeTimer);
		const now = Date.now();
		const next = Math.min(
			...items.flatMap(({ snoozedUntil = 0 }) => (snoozedUntil > now ? [snoozedUntil] : [])),
		);
		if (next === Number.POSITIVE_INFINITY) return;
		// A timer cannot be longer than 24 days; it then only looks again.
		this.#snoozeTimer = setTimeout(
			() => {
				this.#clock.update((count) => count + 1);
				this.#setItems(this.items);
			},
			Math.min(next - now + 50, 2 ** 31 - 1),
		);
	}
}

/** Pinned chats first, then the ones used last. */
const byRank = (a: SessionListItem, b: SessionListItem) =>
	Number(b.pinnedAt !== undefined) - Number(a.pinnedAt !== undefined) ||
	(b.pinnedAt ?? 0) - (a.pinnedAt ?? 0) ||
	sessionSortTime(b) - sessionSortTime(a);

const sentenceCase = (name: string) => {
	const [first = ""] = name;
	return first.toUpperCase() + name.slice(first.length);
};

function sidebarModel(state: State, query: string): SidebarModel {
	const { projects, loading, hasMore } = state;
	const wanted = query.trim().toLowerCase();
	const items = wanted
		? state.items.filter(({ title }) => title.toLowerCase().includes(wanted))
		: state.items;
	const row = (session: SessionListItem) => rowOf(session, state);
	const { active, settled, snoozed } = partitionSessions(items, (item) => isSnoozed(item));
	const pinned = active.filter(({ pinnedAt }) => pinnedAt !== undefined);
	const groups = groupByProject(
		active.filter(({ pinnedAt }) => pinnedAt === undefined),
		(session) => projectOf(session, projects),
		sessionSortTime,
		(id) => projects.find((project) => project.id === id)?.createdAt ?? 0,
	);
	const sections: SidebarSection[] = [
		{ kind: "pinned", key: "pinned", label: "Pinned", rows: pinned.map(row), collapsed: false },
		...groups.map(({ projectId, items: members }): SidebarSection => {
			const project = projects.find(({ id }) => id === projectId);
			return {
				kind: "project",
				key: `project:${projectId ?? "none"}`,
				label:
					projectId === undefined
						? "No Project"
						: project
							? sentenceCase(project.name)
							: "Unknown Project",
				rows: members.map(row),
				collapsed: false,
			};
		}),
		{ kind: "snoozed", key: "snoozed", label: "Snoozed", rows: snoozed.map(row), collapsed: true },
		{ kind: "settled", key: "settled", label: "Settled", rows: settled.map(row), collapsed: true },
	];
	return { sections: sections.filter(({ rows }) => rows.length), projects, loading, hasMore };
}

const projectOf = ({ cwd, projectId }: SessionListItem, projects: readonly Project[]) =>
	projects.find(({ id, path }) => id === projectId || (path !== "" && path === cwd))?.id ??
	projectId;

function projectName(session: SessionListItem, projects: readonly Project[]): string {
	const id = projectOf(session, projects);
	if (id === undefined) return "No Project";
	const project = projects.find((candidate) => candidate.id === id);
	return project ? sentenceCase(project.name) : "Unknown Project";
}

function rowOf(session: SessionListItem, { local, drafts, automations, webhooks, projects }: State): SessionRow {
	const known = local.get(session.id);
	const activity = rowActivity(session, known?.runningSince, known?.waiting ?? false);
	return {
		session,
		activity,
		status: resolveRowStatus(activity, session.rowStatus, isSnoozed(session)),
		titlePending: titleIsPending(session, activity),
		readAction: readAction(session.readAction),
		hasDraft: drafts.has(session.id),
		hasAutomation: automations.has(session.id),
		hasWebhook: webhooks.has(session.id),
		project: projectName(session, projects),
	};
}
