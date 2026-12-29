import { mount, unmount } from "svelte";
import type { Attachment } from "svelte/attachments";
import { copyText } from "./clipboard.ts";
import { iconUrl } from "./icon-urls.ts";
import { faviconHost, faviconUrl } from "$lib/shared/markdown/favicon.ts";
import { hasValidWebHost, isFileLink, resolveFileLink, stripLineSuffix } from "$lib/shared/markdown/file-links.ts";
import FileLinkMenu from "../components/FileLinkMenu.svelte";
import MediaBlock from "../components/MediaBlock.svelte";
import { type ChatContext, chatContextMap } from "./chat-context.ts";
import { fileIconUrl, hasKnownExtension, mediaKindOf } from "./file-icons.ts";
import type { Visual } from "./visual.ts";

const looksLikeFile = (text: string) =>
	!/\s/.test(text) && isFileLink(text) && (text.includes("/") || hasKnownExtension(stripLineSuffix(text)));

/**
 * Upgrades what markdown can only name: pictures on the server, and files. A path is
 * checked against the server first, so a word with a dot in it stays plain text.
 * Existing media files get their player; other files get their icon.
 */
export const enhanceMarkdown =
	(context: ChatContext | undefined, inlineMedia: boolean): Attachment<HTMLElement> =>
	(root) => {
		const mounted: Record<string, unknown>[] = [];
		let stale = false;
		const fs = context?.client.fs;
		const full = (link: string) => resolveFileLink(link, context?.cwd);

		let menu: Record<string, unknown> | undefined;
		const closeMenu = () => {
			if (menu) void unmount(menu);
			menu = undefined;
		};
		const openMenu = (event: MouseEvent, path: string) => {
			if (!context) return;
			event.preventDefault();
			closeMenu();
			menu = mount(FileLinkMenu, {
				target: document.body,
				props: { chat: context, path, x: event.clientX, y: event.clientY, onclose: closeMenu },
			});
		};

		const markFile = (element: HTMLElement, link: string) => {
			const path = full(link);
			fs?.exists(stripLineSuffix(path)).then((found) => {
				if (stale || !found) return;
				element.classList.add("file-chip");
				element.title = path;
				const icon = document.createElement("img");
				icon.src = fileIconUrl(path);
				icon.alt = "";
				icon.className = "file-icon";
				element.prepend(icon);
				element.addEventListener("contextmenu", (event) => openMenu(event, stripLineSuffix(path)));
				const kind = mediaKindOf(path);
				if (inlineMedia && kind && kind !== "image" && element.tagName === "A") showMedia(element, path, kind);
			});
		};

		const showMedia = (after: HTMLElement, path: string, kind: "video" | "audio" | "pdf") => {
			const block = document.createElement("div");
			block.className = "media-slot";
			const visual: Visual = { blocks: [{ type: "media", kind, path: stripLineSuffix(path) }] };
			(after.closest("p") ?? after).after(block);
			mounted.push(
				mount(MediaBlock, { target: block, props: { visual }, context: chatContextMap(context) }),
			);
		};

		// The copy button of a code block; the check shows for 3 seconds, as on the desktop.
		// The Preview / Source button of a markdown block flips what the block shows.
		const onMode = (event: MouseEvent) => {
			const button = (event.target as HTMLElement).closest<HTMLButtonElement>("[data-code-mode]");
			const block = button?.closest<HTMLElement>(".code-block");
			if (!button || !block) return;
			const source = block.dataset.mode === "preview";
			block.dataset.mode = source ? "source" : "preview";
			button.textContent = source ? "Preview" : "Source";
			button.title = source ? "Show preview" : "Show source";
		};
		root.addEventListener("click", onMode);

		const onCopy = async (event: MouseEvent) => {
			const button = (event.target as HTMLElement).closest<HTMLButtonElement>("[data-copy-code]");
			// What is copied is always the source, also while the preview is showing.
			const code = button?.closest(".code-block")?.querySelector(":scope > pre")?.textContent;
			if (!button || code === undefined || !(await copyText(code.replace(/\n$/, "")))) return;
			const glyph = button.querySelector<HTMLElement>(".ui-icon");
			const was = glyph?.style.getPropertyValue("--icon") ?? "";
			glyph?.style.setProperty("--icon", `url("${iconUrl("check")}")`);
			button.title = "Copied!";
			clearTimeout(Number(button.dataset.timer));
			button.dataset.timer = String(
				setTimeout(() => {
					glyph?.style.setProperty("--icon", was);
					button.title = "Copy code";
				}, 3000),
			);
		};
		root.addEventListener("click", onCopy);

		for (const image of root.querySelectorAll<HTMLImageElement>("img[data-local-image]")) {
			const path = full(image.dataset.localImage ?? "");
			fs?.imageUrl(path).then(
				(url) => !stale && (image.src = url),
				() => !stale && image.replaceWith(Object.assign(document.createElement("span"), { className: "missing", textContent: image.alt || "Image unavailable" })),
			);
		}
		// A site's icon stands before its link, as on the desktop; the picture shows once it has arrived.
		for (const link of root.querySelectorAll<HTMLAnchorElement>("a[target=_blank]")) {
			const href = link.getAttribute("href") ?? "";
			const host = hasValidWebHost(href) ? faviconHost(href) : undefined;
			if (!host) continue;
			const icon = document.createElement("img");
			icon.alt = "";
			icon.className = "favicon";
			icon.onload = () => (icon.style.visibility = "visible");
			icon.onerror = () => icon.remove();
			icon.style.visibility = "hidden";
			icon.src = faviconUrl(host);
			link.classList.add("with-favicon");
			link.prepend(icon);
		}
		for (const link of root.querySelectorAll<HTMLElement>("a[data-file-link]")) {
			const target = link.dataset.fileLink ?? "";
			if (isFileLink(target)) markFile(link, target);
		}
		for (const code of root.querySelectorAll<HTMLElement>(":not(pre) > code")) {
			const text = code.textContent?.trim() ?? "";
			if (looksLikeFile(text)) markFile(code, text);
		}

		return () => {
			root.removeEventListener("click", onCopy);
			root.removeEventListener("click", onMode);
			stale = true;
			closeMenu();
			for (const instance of mounted) void unmount(instance);
		};
	};
