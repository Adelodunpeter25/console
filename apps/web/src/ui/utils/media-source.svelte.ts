import type { ServerClient } from "$lib/core/client.ts";
import { isRemote } from "./visual.ts";

/** What to load a file from: a remote address as it is, a local file through the server. */
export function useMediaUrl(
	client: () => ServerClient | undefined,
	path: () => string,
	kind: () => "media" | "image" | "pdf-page",
	page: () => number = () => 1,
) {
	let url = $state<string>();
	let failed = $state(false);

	$effect(() => {
		const target = path();
		const how = kind();
		const at = page();
		url = undefined;
		failed = false;
		if (isRemote(target)) {
			url = target;
			return;
		}
		const fs = client()?.fs;
		if (!fs) {
			failed = true;
			return;
		}
		let stale = false;
		const signed =
			how === "image" ? fs.imageUrl(target) : how === "pdf-page" ? fs.pdfPageUrl(target, at) : fs.mediaUrl(target);
		signed.then(
			(next) => {
				if (!stale) url = next;
			},
			() => {
				if (!stale) failed = true;
			},
		);
		return () => {
			stale = true;
		};
	});

	return {
		get url() {
			return url;
		},
		get failed() {
			return failed;
		},
	};
}
