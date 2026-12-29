import { getContext, setContext } from "svelte";
import type { ServerClient } from "$lib/core/client.ts";
import type { FileChange } from "$lib/core/types/session.ts";

/** What the parts of one open chat need from it: the server for files and diffs, and chat actions. */
export type ChatContext = {
	client: ServerClient;
	sessionId: string;
	cwd?: string;
	/** Starts a new chat with the history up to a message and opens it. */
	fork?: (messageId: string) => void;
	/** Quotes text into the composer. */
	cite?: (text: string) => void;
	/** The files each tool call changed, by call id: what an edit row shows inline. */
	changesOf?: (callId: string) => readonly FileChange[];
};

const KEY = Symbol("chat");

export const provideChat = (context: ChatContext) => setContext(KEY, context);

/** The same context for a component mounted by hand, which does not inherit it. */
export const chatContextMap = (context: ChatContext | undefined) =>
	new Map<symbol, unknown>(context ? [[KEY, context]] : []);
export const useChat = () => getContext<ChatContext | undefined>(KEY);
