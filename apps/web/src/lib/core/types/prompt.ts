import type { Prompt as WirePrompt } from "$lib/gen/console/v1/prompt_pb";

/** A saved prompt: shown as a chip in chats, and sent as is when picked. */
export type SavedPrompt = {
	id: string;
	name: string;
	content: string;
	enabled: boolean;
	/** Empty for every project. */
	projectId: string;
	createdAt: number;
};

export const savedPromptFrom = (prompt: WirePrompt): SavedPrompt => ({
	id: prompt.id,
	name: prompt.name,
	content: prompt.content,
	enabled: prompt.enabled,
	projectId: prompt.projectId,
	createdAt: Number(prompt.createdAt),
});
