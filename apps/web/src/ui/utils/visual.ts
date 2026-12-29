export type VisualBlock =
	| { type: "image"; path: string; ref?: string; mimeType?: string; alt?: string }
	| { type: "media"; kind: "pdf" | "audio" | "video"; path: string; label?: string; pages?: number; mimeType?: string };

export type Visual = { title?: string; blocks: VisualBlock[] };

const isObject = (value: unknown): value is Record<string, unknown> =>
	typeof value === "object" && value !== null && !Array.isArray(value);

/** The media a tool result asks the chat to show; anything it does not know is left out. */
export function parseVisual(spec: unknown): Visual | undefined {
	if (!isObject(spec) || !Array.isArray(spec.blocks)) return undefined;
	const blocks: VisualBlock[] = [];
	for (const block of spec.blocks) {
		if (!isObject(block) || typeof block.path !== "string") continue;
		const { path } = block;
		const text = (key: string) => (typeof block[key] === "string" ? (block[key] as string) : undefined);
		if (block.type === "image") {
			blocks.push({ type: "image", path, ref: text("ref"), mimeType: text("mimeType"), alt: text("alt") });
		} else if (block.type === "media" && ["pdf", "audio", "video"].includes(String(block.kind))) {
			blocks.push({
				type: "media",
				kind: block.kind as "pdf" | "audio" | "video",
				path,
				label: text("label"),
				pages: typeof block.pages === "number" ? block.pages : undefined,
				mimeType: text("mimeType"),
			});
		}
	}
	return blocks.length ? { title: typeof spec.title === "string" ? spec.title : undefined, blocks } : undefined;
}

export const isRemote = (path: string) => /^(?:https?:|data:|blob:)/i.test(path);
