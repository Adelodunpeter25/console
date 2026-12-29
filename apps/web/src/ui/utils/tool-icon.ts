/** The icon file for the key the server names on each tool call; the wrench is the fallback. */
const ICONS: Record<string, string> = {
	sparkle: "sparkle",
	terminal: "terminal",
	pencil: "pencil",
	file: "file",
	folder: "folder",
	search: "search",
	globe: "globe",
	computer: "computer",
	chart: "chart-column",
	list: "list",
	memory: "memory-stick",
	package: "package",
};

export const toolIcon = (key: string | undefined): string => (key && ICONS[key]) || "wrench";
