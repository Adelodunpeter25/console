<script lang="ts">
	import type { ChatController, ServerHandle } from "$lib/index.ts";
	import Composer from "../composer/Composer.svelte";
	import PillRow from "../composer/PillRow.svelte";
	import WorkspaceFooter from "../composer/WorkspaceFooter.svelte";
	import ChatTranscript from "../transcript/ChatTranscript.svelte";
	import { provideChat } from "../utils/chat-context.ts";

	let {
		chat,
		handle,
		cwd,
		onopen,
		active = false,
	}: { chat: ChatController; handle: ServerHandle; cwd?: string; onopen?: (sessionId: string) => void; active?: boolean } = $props();

	let input = $state<HTMLTextAreaElement>();


	function edit(value: string) {
		const area = input;
		if (!area) return;
		const caret = chat.composer.replace(0, area.value.length, value);
		area.value = chat.composer.state.get().text;
		area.focus();
		area.setSelectionRange(caret, caret);
	}

	// The chat and server never change under a mounted view; the pane remounts it for another chat.
	// svelte-ignore state_referenced_locally
	provideChat({
		client: handle.client,
		sessionId: chat.sessionId,
		get cwd() {
			return cwd;
		},
		fork: async (messageId) => {
			try {
				onopen?.((await handle.forkChat(chat.sessionId, messageId)).id);
			} catch {
				// The server could not fork; the chat stays as it is.
			}
		},
		changesOf: (callId) => chat.changes.get().files.filter((change) => change.toolCallId === callId),
		cite: (quote) => {
			const area = input;
			if (!area) return;
			// On its own line when text already stands before the caret.
			const caret = area.selectionStart ?? area.value.length;
			const lead = caret > 0 && area.value[caret - 1] !== "\n" ? "\n" : "";
			const after = chat.composer.replace(caret, caret, lead + quote);
			area.value = chat.composer.state.get().text;
			area.style.height = "auto";
			area.style.height = `${Math.min(area.scrollHeight, 220)}px`;
			area.focus();
			area.setSelectionRange(after, after);
		},
	});
</script>

{#snippet pills()}
	<PillRow {chat} onedit={edit} />
{/snippet}

<ChatTranscript {chat} {pills} />
<Composer {chat} {handle} catalog={handle.catalog} isActive={active} bind:inputRef={input} />
<WorkspaceFooter {chat} {handle} sessionId={chat.sessionId} />
