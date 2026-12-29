// Copies the desktop's icons into src/assets/icons so the web app builds from its own folder.
// Without the desktop folder (a build of apps/web alone) the committed copy is used as it is.
import { copyFileSync, existsSync, mkdirSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

const from = fileURLToPath(new URL("../../desktop/assets/icons/", import.meta.url));
const to = fileURLToPath(new URL("../src/assets/icons/", import.meta.url));

if (existsSync(from)) {
	mkdirSync(to, { recursive: true });
	for (const name of readdirSync(from)) if (name.endsWith(".svg")) copyFileSync(from + name, to + name);
}
