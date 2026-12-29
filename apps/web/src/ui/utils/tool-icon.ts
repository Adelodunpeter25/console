import {
	ChartColumn,
	Code,
	File,
	Folder,
	Globe,
	List,
	MemoryStick,
	Monitor,
	Package,
	Pencil,
	Search,
	Sparkles,
	Terminal,
	Wrench,
} from "@lucide/svelte";

/** The icon for the key the server names on each tool call; the wrench is the fallback. */
const ICONS: Record<string, typeof Wrench> = {
	sparkle: Sparkles,
	terminal: Terminal,
	code: Code,
	pencil: Pencil,
	file: File,
	folder: Folder,
	search: Search,
	globe: Globe,
	computer: Monitor,
	chart: ChartColumn,
	list: List,
	memory: MemoryStick,
	package: Package,
};

export const toolIcon = (key: string | undefined) => (key && ICONS[key]) || Wrench;
