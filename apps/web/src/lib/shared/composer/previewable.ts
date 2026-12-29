import { mentionKind } from "./mentions.ts";

const TEXT = /\.(txt|md|mdx|markdown|json|jsonc|ya?ml|toml|ini|env|csv|tsv|log|rs|go|py|rb|php|java|kt|kts|swift|c|h|cc|cpp|hpp|cs|js|jsx|mjs|cjs|ts|tsx|svelte|vue|html?|css|scss|less|sh|bash|zsh|fish|sql|xml|gradle|lock|conf|cfg|diff|patch)$/i;
const RASTER = /\.(png|jpe?g|gif|webp|bmp|ico|avif)$/i;

export const isRasterImage = (path: string) => RASTER.test(path);

/** Whether a chip over this path gets a card on hover: a thumbnail, or the start of the text. */
export function previewable(path: string): boolean {
	if (mentionKind(path) !== "file" || /[\\/]$/.test(path)) return false;
	return isRasterImage(path) || path.includes("/pastes/") || TEXT.test(path);
}
