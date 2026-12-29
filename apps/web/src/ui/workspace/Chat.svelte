<script lang="ts">
	import type { ChatController, ServerHandle } from "$lib/index.ts";
	import Composer from "../composer/Composer.svelte";
	import ChatTranscript from "../transcript/ChatTranscript.svelte";
	import { provideChat } from "../utils/chat-context.ts";
	import { windowShortcuts } from "../utils/shortcuts.ts";

	let {
		chat,
		handle,
		cwd,
		onopen,
	}: { chat: ChatController; handle: ServerHandle; cwd?: string; onopen?: (sessionId: string) => void } = $props();

	let input = $state<HTMLTextAreaElement>();

	$effect(() =>
		windowShortcuts({
			Escape: () => {
				if (chat.run.get().status !== "idle" && !document.querySelector("[role=listbox]")) void chat.abort();
			},
			"$mod+Shift+L": (event) => {
				event.preventDefault();
				input?.focus();
			},
		}),
	);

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
		cite: (text) => {
			const area = input;
			if (!area) return;
			const caret = chat.composer.paste(text, area.value.length);
			area.value = chat.composer.state.get().text;
			area.focus();
			area.setSelectionRange(caret, caret);
		},
	});
</script>

<ChatTranscript {chat} />
<Composer {chat} catalog={handle.catalog} bind:inputRef={input} />
