<script lang="ts">
	import Icon from "../components/Icon.svelte";
	import type { Branch, ChatController, ServerHandle } from "$lib/index.ts";
	import { errorText } from "$lib/core/errors.ts";
	import { baseName } from "$lib/shared/path.ts";
	import DropdownMenu, { type Choice } from "../components/DropdownMenu.svelte";
	import UsageMeter from "../components/UsageMeter.svelte";
	import { useReadable } from "../utils/use-readable.svelte.ts";

	let { chat, handle, sessionId }: { chat: ChatController; handle: ServerHandle; sessionId: string } = $props();

	const sidebar = useReadable(() => handle.sessions);
	const transcript = useReadable(() => chat.transcript);

	let branches = $state<readonly Branch[]>([]);
	let isRepository = $state(false);
	let loaded = $state(false);
	let switching = $state(false);
	let failure = $state<string>();

	const session = $derived(handle.sessions.items.find((item) => item.id === sessionId));
	const projects = $derived(sidebar.current?.projects ?? []);
	const project = $derived(projects.find(({ id }) => id === session?.projectId));
	// A chat that has begun keeps its project, as on the desktop.
	const locked = $derived((transcript.current?.turns.length ?? 0) > 0);
	const projectLabel = $derived(project?.name ?? (session?.cwd ? baseName(session.cwd) : "No project"));
	const projectChoices = $derived<Choice[]>([
		...projects.map(({ id, name }) => ({ value: id, label: name })),
		{ value: "", label: "No project" },
	]);

	const current = $derived(branches.find((branch) => branch.current && !branch.remote)?.name);
	const branchChoices = $derived<Choice[]>(branches.filter((b) => !b.remote).map((b) => ({ value: b.name, label: b.name })));
	const branchEnabled = $derived(!!session?.cwd && loaded && isRepository && !switching && branchChoices.length > 0);
	const branchLabel = $derived(
		switching
			? "Switching…"
			: !session?.cwd
				? "No branch"
				: !loaded
					? "Loading…"
					: !isRepository
						? "No Git repository"
						: (current ?? "No branch"),
	);

	$effect(() => {
		const cwd = session?.cwd;
		loaded = false;
		if (!cwd) return;
		const controller = new AbortController();
		handle.client.git.branches(cwd, controller.signal).then(
			(found) => {
				branches = found.branches;
				isRepository = found.isRepository;
				loaded = true;
			},
			() => {
				if (controller.signal.aborted) return;
				branches = [];
				isRepository = false;
				loaded = true;
			},
		);
		return () => controller.abort();
	});

	async function chooseProject(id: string) {
		failure = undefined;
		const next = projects.find((candidate) => candidate.id === id);
		try {
			const header = await handle.client.sessions.update(sessionId, next ? { cwd: next.path, projectId: next.id } : { projectId: null });
			handle.sessions.upsert(header);
		} catch (error) {
			failure = `Unable to change the project: ${errorText(error)}`;
		}
	}

	async function checkout(name: string) {
		const cwd = session?.cwd;
		if (!cwd || name === current) return;
		failure = undefined;
		switching = true;
		try {
			await handle.client.git.checkout(cwd, name);
			branches = branches.map((branch) => ({ ...branch, current: !branch.remote && branch.name === name }));
		} catch (error) {
			failure = `Unable to switch to ${name}: ${errorText(error)}`;
		} finally {
			switching = false;
		}
	}
</script>

<div class="footer">
	<div class="bar">
		{#if locked}
			<span class="chip disabled" title="A chat keeps its project once it has begun"><Icon name="lock" size={11} /><span class="label">{projectLabel}</span></span>
		{:else}
			<DropdownMenu heading="Project" choices={projectChoices} selected={session?.projectId ?? ""} onchoose={chooseProject}>
				{#snippet trigger({ open })}
					<span class={["chip", open && "open"]}>
						{#if project}<Icon name="folder" size={11} />{:else}<Icon name="x" size={11} />{/if}
						<span class="label">{projectLabel}</span>
					</span>
				{/snippet}
			</DropdownMenu>
		{/if}
		{#if branchEnabled}
			<DropdownMenu heading="Branch" choices={branchChoices} selected={current} onchoose={checkout}>
				{#snippet trigger({ open })}
					<span class={["chip", open && "open"]}><Icon name="git-branch" size={11} /><span class="label">{branchLabel}</span></span>
				{/snippet}
			</DropdownMenu>
		{:else}
			<span class="chip disabled"><Icon name="git-branch" size={11} /><span class="label">{branchLabel}</span></span>
		{/if}
		{#if failure}<span class="failure" role="alert">{failure}</span>{/if}
		<span class="spacer"></span>
		<UsageMeter {chat} {handle} />
	</div>
</div>

<style>
	.footer {
		padding: 4px 20px 8px;
		background: var(--composer);
	}

	.bar {
		display: flex;
		align-items: center;
		gap: 2px;
		width: 768px;
		max-width: 100%;
		height: 28px;
		margin: 0 auto;
		padding: 0 10px;
		font-size: 11px;
		line-height: 14px;
	}

	.chip {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 24px;
		max-width: 200px;
		padding: 0 7px;
		border-radius: 6px;
		color: var(--text-secondary);
		cursor: pointer;
	}

	.chip:hover,
	.open {
		background: var(--hover);
	}

	.disabled {
		cursor: default;
		opacity: 0.7;
	}

	.disabled:hover {
		background: transparent;
	}

	.chip :global(.ui-icon) {
		flex: none;
		color: var(--text-tertiary);
	}

	.label {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.failure {
		padding-left: 8px;
		color: var(--danger);
	}

	.spacer {
		flex: 1;
	}
</style>
