const icons = import.meta.glob<string>("../../assets/file-types/*.svg", {
	query: "?url",
	import: "default",
	eager: true,
});

const urlFor = (key: string) => icons[`../../assets/file-types/${key}.svg`] ?? icons["../../assets/file-types/file.svg"];

const NAMED: [RegExp, string][] = [
	[/^readme/, "readme"],
	[/^(license|licence|copying)/, "certificate"],
	[/^(dockerfile|compose\.)/, "docker"],
	[/^(cmakelists\.txt|cmake\.)/, "cmake"],
	[/^(makefile|justfile)/, "makefile"],
	[/^(cargo\.toml|cargo\.lock|rust-toolchain\.toml)$/, "rust"],
	[/^(go\.mod|go\.sum|go\.work)$/, "go"],
	[/^package\.json$/, "nodejs"],
	[/^package-lock\.json$/, "npm"],
	[/^\.env/, "settings"],
];

const EXTENSIONS: Record<string, string> = {
	rs: "rust", js: "javascript", mjs: "javascript", cjs: "javascript",
	ts: "typescript", mts: "typescript", cts: "typescript", jsx: "react", tsx: "react",
	py: "python", pyi: "python", go: "go", c: "c", h: "c", m: "c",
	cc: "cpp", cpp: "cpp", cxx: "cpp", hh: "cpp", hpp: "cpp", hxx: "cpp", mm: "cpp",
	cs: "csharp", swift: "swift", kt: "kotlin", kts: "kotlin", java: "java", rb: "ruby", php: "php",
	html: "html", htm: "html", css: "css", less: "css", scss: "sass", sass: "sass",
	json: "json", jsonc: "json", jsonl: "json", yaml: "yaml", yml: "yaml",
	xml: "xml", xsl: "xml", plist: "xml", md: "markdown", mdx: "markdown", markdown: "markdown",
	sh: "console", bash: "console", zsh: "console", fish: "console", sql: "database",
	svelte: "svelte", vue: "vue", graphql: "graphql", gql: "graphql", diff: "diff", patch: "diff",
	toml: "settings", ini: "settings", cfg: "settings", conf: "settings", env: "settings",
	png: "image", jpg: "image", jpeg: "image", gif: "image", webp: "image", avif: "image", ico: "image", tiff: "image",
	svg: "svg", pdf: "pdf", mp3: "audio", wav: "audio", flac: "audio", ogg: "audio", m4a: "audio",
	mp4: "video", mov: "video", avi: "video", webm: "video", mkv: "video",
	zip: "zip", gz: "zip", tgz: "zip", bz2: "zip", xz: "zip", "7z": "zip", rar: "zip", tar: "zip", jar: "zip",
	wasm: "webassembly", wat: "webassembly", lua: "lua", dart: "dart", astro: "astro",
	ex: "elixir", exs: "elixir", erl: "erlang", hrl: "erlang", hs: "haskell", jl: "julia",
	ml: "ocaml", pl: "perl", scala: "scala", tex: "tex", zig: "zig", nix: "nix", proto: "proto",
	exe: "exe", dll: "exe", so: "exe", dylib: "exe", lock: "lock",
};

/** The icon file for a name or path; a key the server sent, such as `typescript`, works too. */
export function fileIconUrl(pathOrKey: string, isKey = false): string {
	if (isKey) return urlFor(pathOrKey);
	const name = (pathOrKey.split(/[/\\]/).at(-1) ?? pathOrKey).toLowerCase();
	const named = NAMED.find(([pattern]) => pattern.test(name));
	if (named) return urlFor(named[1]);
	const dot = name.lastIndexOf(".");
	return urlFor((dot > 0 && EXTENSIONS[name.slice(dot + 1)]) || "file");
}

/** Whether a name ends in an extension worth looking up, so ordinary words with a dot are not. */
export const hasKnownExtension = (path: string) => {
	const dot = path.lastIndexOf(".");
	return dot > 0 && path.slice(dot + 1).toLowerCase() in EXTENSIONS;
};

export type MediaKind = "image" | "video" | "audio" | "pdf" | undefined;

/** What a file is, from its extension, so a chat knows how to show it. */
export function mediaKindOf(path: string): MediaKind {
	const key = EXTENSIONS[path.split(/[?#]/)[0].split(".").at(-1)?.toLowerCase() ?? ""];
	return key === "image" || key === "svg" ? "image" : key === "video" || key === "audio" || key === "pdf" ? key : undefined;
}
