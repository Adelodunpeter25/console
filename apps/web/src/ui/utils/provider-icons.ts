const icons = import.meta.glob<string>("../../assets/providers/provider-*.svg", {
	query: "?raw",
	import: "default",
	eager: true,
});

const ALIASES: Record<string, string> = { anthropic: "claude", chatgpt: "codex", openai: "codex", google: "antigravity" };

/** The logo of a model provider as a safe `url()` for a mask; undefined when there is none. */
export function providerIconUrl(provider: string): string | undefined {
	const name = provider.toLowerCase();
	const svg = icons[`../../assets/providers/provider-${ALIASES[name] ?? name}.svg`];
	return svg && `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

/** The colour of a provider's mark; the rest are drawn in the text colour. */
export const providerColor = (provider: string): string | undefined =>
	({ antigravity: "#e2795b", claude: "#d97757", anthropic: "#d97757", deepseek: "#4d6bfe" })[provider.toLowerCase()];
