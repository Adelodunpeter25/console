/** The highlighter's language name for a file path, or undefined for unknown types. */
export function languageForPath(path: string): string | undefined {
	const ext = path.split(/[/\\]/).at(-1)?.split(".").at(-1)?.toLowerCase();
	switch (ext) {
		case "ts":
			return "typescript";
		case "tsx":
			return "tsx";
		case "js":
		case "mjs":
		case "cjs":
			return "javascript";
		case "jsx":
			return "tsx";
		case "json":
			return "json";
		case "rs":
			return "rust";
		case "go":
			return "go";
		case "svelte":
			return "svelte";
		case "css":
		case "scss":
			return "css";
		case "html":
		case "htm":
			return "html";
		case "md":
		case "markdown":
			return "markdown";
		case "py":
			return "python";
		case "sh":
		case "bash":
		case "zsh":
			return "shell";
		case "kt":
		case "kts":
			return "kotlin";
		case "yml":
		case "yaml":
			return "yaml";
		case "toml":
			return "toml";
		case "xml":
			return "xml";
		case "sql":
			return "sql";
		case "diff":
		case "patch":
			return "diff";
		default:
			return undefined;
	}
}
