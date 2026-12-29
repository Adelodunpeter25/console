// A copy of the desktop's icons; `bun run icons` refreshes it, and dev and build do that first.
const files = import.meta.glob<string>("../../assets/icons/*.svg", {
	query: "?url",
	import: "default",
	eager: true,
});

const urls = new Map(
	Object.entries(files).map(([path, url]) => [path.slice(path.lastIndexOf("/") + 1, -4), url]),
);

export const iconUrl = (name: string): string | undefined => urls.get(name);
