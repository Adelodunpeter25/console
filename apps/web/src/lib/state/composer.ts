import { errorText } from "$lib/core/errors.ts";
import type { DraftService } from "$lib/core/services/drafts.ts";
import type { RunService } from "$lib/core/services/run.ts";
import { type Readable, Store } from "$lib/core/store.ts";
import type { BrowserAnnotation, ImageAttachment } from "$lib/core/types/agent.ts";
import type { Draft, DraftComment, FloatingChoices } from "$lib/core/types/draft.ts";
import { formatFileComment } from "$lib/shared/composer/file-comments.ts";
import {
	adjustMentions,
	type Chip,
	type ComposerMention,
	imageChip,
	imageNumber,
	type MentionStatus,
	mentionsFromContextFiles,
	reconcileMentions,
} from "$lib/shared/composer/mentions.ts";
import { isLargePaste, pasteLines } from "$lib/shared/composer/paste.ts";
import { charAt, charBefore, isSpace } from "$lib/shared/text.ts";

const PUSH_DELAY_MS = 500;
/** Figure spaces that hold the room for a chip's icon in the box; they never leave it. */
export const CHIP_SLOT_CHAR = "\u2007";
export const CHIP_SLOT = CHIP_SLOT_CHAR.repeat(2);
const MAX_UPLOAD_BYTES = 50 * 1024 * 1024;
const IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/** A picture in the message, shown as the `[Image N]` chip with its position. */
export type StagedImage = ImageAttachment & {
	/** Resolves once the upload is over, to the server's path or to nothing when it failed. */
	uploaded: Promise<string | undefined>;
};

export type ComposerState = {
	text: string;
	mentions: readonly ComposerMention[];
	/** Chips whose upload has not landed, by their path. */
	uploads: ReadonlyMap<string, MentionStatus>;
	images: readonly StagedImage[];
	comments: readonly DraftComment[];
	annotations: readonly BrowserAnnotation[];
};

/** A message taken out of the composer, ready to send. */
export type Submission = {
	prompt: string;
	contextFiles: string[];
	images: readonly StagedImage[];
	annotations: BrowserAnnotation[];
	/** What to put back if the message cannot be sent; absent when it was not written in the composer. */
	state?: ComposerState;
};

const EMPTY: ComposerState = {
	text: "",
	mentions: [],
	uploads: new Map(),
	images: [],
	comments: [],
	annotations: [],
};

export type ComposerOptions = {
	sessionId: string;
	/** Where files and pastes go when it is not the chat itself; a chat not yet created uses `unsent`. */
	uploadId?: string;
	/** The new-chat card's choices, saved with its draft. */
	floating?: () => FloatingChoices | undefined;
	/** A draft from the server was taken in. */
	onadopt?: (draft: Draft) => void;
	runs: RunService;
	drafts: DraftService;
	/** Shows a problem to the user. */
	fail(message: string): void;
};

/**
 * The message being written in one chat. Its text, chips and comments follow the
 * chat across devices; the draft edited last wins.
 */
export class Composer {
	readonly #options: ComposerOptions;
	readonly #state = new Store<ComposerState>(EMPTY);
	#uploadCount = 0;
	/** When a person last edited the draft, here or on the device it came from. */
	#updatedAt = 0;
	/** There are edits the server has not confirmed. */
	#dirty = false;
	#pushTimer?: ReturnType<typeof setTimeout>;

	constructor(options: ComposerOptions) {
		this.#options = options;
	}

	get #uploadId() {
		return this.#options.uploadId ?? this.#options.sessionId;
	}

	/** Text of the large pastes made here, by the path their chip holds, for the chip's hover card. */
	readonly #pasted = new Map<string, string>();

	get pasted(): ReadonlyMap<string, string> {
		return this.#pasted;
	}

	get state(): Readable<ComposerState> {
		return this.#state;
	}

	/**
	 * Takes the whole text of an input after the user edited it. `cursor` is where
	 * the caret stands now, which tells apart edits that leave the same text.
	 */
	input(text: string, cursor = text.length) {
		const { text: before } = this.#state.get();
		if (text === before) return;
		let kept = 0;
		const maxKept = Math.min(before.length, text.length - cursor);
		while (kept < maxKept && before.at(-1 - kept) === text.at(-1 - kept)) kept += 1;
		const max = Math.min(before.length, text.length) - kept;
		let start = 0;
		while (start < max && before[start] === text[start]) start += 1;
		this.replace(start, before.length - kept, text.slice(start, text.length - kept));
	}

	/** Replaces a range of the text and returns where the caret goes. */
	replace(from: number, to: number, insert: string): number {
		const before = this.#state.get();
		// The text may have changed since the caller read these positions.
		const start = Math.min(from, before.text.length);
		this.#splice(start, Math.max(start, to), insert);
		const left = new Set(this.#state.get().mentions.map(imageNumber));
		const gone = before.mentions.flatMap((mention) => {
			const number = imageNumber(mention);
			return number === undefined || left.has(number) ? [] : [number];
		});
		return this.#dropImages(gone, start + insert.length);
	}

	/** Puts a chip in place of a range, such as an autocomplete word; returns the caret. */
	insertChip(start: number, end: number, { path, label }: Chip): number {
		const { mentions, text } = this.#state.get();
		// A caret inside another chip would split it, so go just after that one.
		const hit = mentions.find((mention) => mention.start < start && start < mention.end);
		if (hit) return this.insertChip(hit.end, hit.end, { path, label });
		const before = charBefore(text, start);
		const after = charAt(text, end);
		const lead = !before || isSpace(before) ? "" : " ";
		const trail = after && isSpace(after) ? "" : " ";
		const cursor = this.replace(start, end, lead + CHIP_SLOT + label + trail);
		const at = cursor - trail.length - label.length;
		this.#set({
			mentions: reconcileMentions(
				[...this.#state.get().mentions, { start: at, end: at + label.length, path, label }],
				this.#state.get().text,
			),
		});
		return cursor;
	}

	/** Removes a chip with the room kept for its icon, and a space that would be left doubled. Returns the caret. */
	removeChip(mention: ComposerMention): number {
		const { text } = this.#state.get();
		let from = mention.start;
		if (text.slice(0, from).endsWith(CHIP_SLOT)) from -= CHIP_SLOT.length;
		let to = mention.end;
		if ((!charBefore(text, from) || isSpace(charBefore(text, from))) && isSpace(charAt(text, to))) to += 1;
		return this.replace(from, to, "");
	}

	/** The chip Backspace (`forward` false) or Delete would hit at `cursor`; either takes it whole. */
	chipAtCaret(cursor: number, forward: boolean): ComposerMention | undefined {
		const { text, mentions } = this.#state.get();
		return mentions.find(({ start, end }) => {
			const slot = text.slice(0, start).endsWith(CHIP_SLOT) ? start - CHIP_SLOT.length : start;
			// The space after a chip is part of it, as on the desktop.
			const tail = isSpace(charAt(text, end)) ? end + 1 : end;
			return forward ? slot <= cursor && cursor < end : slot < cursor && cursor <= tail;
		});
	}

	/** Pastes text over a selection. A large paste is uploaded and becomes a chip. */
	paste(text: string, start: number, end = start): number {
		if (!isLargePaste(text)) return this.replace(start, end, text);
		const { runs, fail } = this.#options;
		const sessionId = this.#uploadId;
		const placeholder = this.#placeholder("paste");
		const label = `pasted ${pasteLines(text).toLocaleString("en-US")} lines`;
		const cursor = this.insertChip(start, end, { path: placeholder, label });
		this.#setUpload(placeholder, "uploading");
		this.#pasted.set(placeholder, text);
		runs.paste(sessionId, text).then(
			({ path }) => {
				// The card keeps reading the same words from where the chip now points.
				this.#pasted.set(path, text);
				this.#pasted.delete(placeholder);
				this.#uploaded(placeholder, path);
			},
			(error) => {
				const chip = this.#state.get().mentions.find(({ path }) => path === placeholder);
				this.#setUpload(placeholder, undefined);
				if (chip) this.replace(chip.start, chip.end, text);
				fail(`Paste upload failed: ${errorText(error)}`);
			},
		);
		return cursor;
	}

	/** Attaches pictures and files at the caret; returns where it goes. */
	async addFiles(files: Iterable<File>, cursor: number): Promise<number> {
		let at = cursor;
		for (const file of files) {
			if (file.size > MAX_UPLOAD_BYTES) {
				this.#options.fail(`Skipped ${file.name}: over the 50 MB upload limit.`);
			} else if (IMAGE_TYPES.includes(file.type)) {
				at = await this.#addImage(file, at);
			} else {
				at = this.#addFile(file, at);
			}
		}
		return at;
	}

	/** Removes a picture with its chip; `number` is the one its chip shows. */
	removeImage(number: number) {
		const chip = this.#state.get().mentions.find((mention) => imageNumber(mention) === number);
		if (chip) this.replace(chip.start, chip.end, "");
		else this.#dropImages([number], 0);
	}

	setComments(comments: readonly DraftComment[]) {
		this.#set({ comments });
		this.#edited();
	}

	setAnnotations(annotations: readonly BrowserAnnotation[]) {
		this.#set({ annotations });
	}

	/** Fills the composer with an earlier message whose chip positions are not known. */
	restore(message: {
		prompt: string;
		contextFiles: readonly string[];
		attachments: readonly ImageAttachment[];
		annotations: readonly BrowserAnnotation[];
	}) {
		this.#set({
			...EMPTY,
			text: message.prompt,
			mentions: mentionsFromContextFiles(message.prompt, message.contextFiles),
			images: message.attachments.map((image) => ({
				...image,
				uploaded: Promise.resolve(image.path),
			})),
			annotations: message.annotations,
		});
		this.#edited();
	}

	/** Puts back a message that could not be sent. False when something new was written since. */
	putBack({ state }: Submission): boolean {
		if (!state || !this.isEmpty) return false;
		this.#set(state);
		this.#edited();
		return true;
	}

	get isEmpty() {
		const { text, images, comments, annotations } = this.#state.get();
		return !text.trim() && !images.length && !comments.length && !annotations.length;
	}

	/** Takes the message out for sending. Nothing when it is empty or a file is still uploading. */
	take(): Submission | undefined {
		const state = this.#state.get();
		if ([...state.uploads.values()].includes("uploading")) {
			this.#options.fail("A file is still uploading. Send again once its chip finishes.");
			return undefined;
		}
		const comments = state.comments.flatMap(({ path, startLine, endLine, text }) => {
			const lines = startLine === endLine ? `${startLine}` : `${startLine}–${endLine}`;
			return text.trim() ? [formatFileComment({ path, lines, text: text.trim() })] : [];
		});
		const prompt = [state.text.replaceAll(CHIP_SLOT_CHAR, "").trim(), ...comments].filter(Boolean).join("\n\n");
		if (!prompt) return undefined;
		this.#set(EMPTY);
		this.#edited();
		return {
			prompt,
			contextFiles: readyMentions(state).map(({ path }) => path),
			images: state.images,
			annotations: [...state.annotations],
			state,
		};
	}

	/** Takes the server's draft when it was edited later than the one here. */
	adopt(remote: Draft | undefined) {
		// Edits waiting to be sent are newer than anything the server can have.
		if (!remote || this.#pushTimer !== undefined || remote.updatedAt <= this.#updatedAt) return;
		this.#updatedAt = remote.updatedAt;
		this.#dirty = false;
		const { text, images } = this.#state.get();
		const { comments } = remote;
		// Usually the same text again; writing it back would only move the caret.
		if (text === remote.text) {
			this.#set({ comments });
			this.#options.onadopt?.(remote);
			return;
		}
		const mentions = remote.mentions.filter((mention) => {
			// Pictures stay on the device they were added on.
			const number = imageNumber(mention);
			return number === undefined || number <= images.length;
		});
		this.#set({ text: remote.text, mentions, comments, uploads: new Map() });
		this.#options.onadopt?.(remote);
	}

	/** Reads the draft again after another device changed it. */
	async pull() {
		const { drafts, sessionId } = this.#options;
		this.adopt(await drafts.get(sessionId).catch(() => undefined));
	}

	/** Sends the edits the server does not have yet. */
	async push() {
		clearTimeout(this.#pushTimer);
		this.#pushTimer = undefined;
		if (!this.#dirty) return;
		const { drafts, sessionId } = this.#options;
		const state = this.#state.get();
		const updatedAt = this.#updatedAt;
		const draft: Draft = {
			text: state.text,
			mentions: readyMentions(state),
			comments: [...state.comments],
			updatedAt,
			floating: this.#options.floating?.(),
		};
		// A failed push leaves the edits marked, for the next edit or connection.
		const reply = await drafts.put(sessionId, draft).catch(() => undefined);
		if (!reply || this.#updatedAt !== updatedAt) return;
		this.#dirty = false;
		if (!reply.applied) this.adopt(reply.draft);
	}

	async #addImage(file: File, cursor: number): Promise<number> {
		const { runs } = this.#options;
		const sessionId = this.#uploadId;
		const data = await base64(file);
		const uploaded = runs.upload(sessionId, file, file.name || "image").then(
			({ path }) => path,
			// The picture then travels inside the prompt.
			() => undefined,
		);
		const images = [...this.#state.get().images, { data, mimeType: file.type, uploaded }];
		this.#set({ images });
		return this.insertChip(cursor, cursor, imageChip(images.length));
	}

	#addFile(file: File, cursor: number): number {
		const { runs, fail } = this.#options;
		const sessionId = this.#uploadId;
		const name = file.name || "file";
		const placeholder = this.#placeholder(name);
		const at = this.insertChip(cursor, cursor, { path: placeholder, label: name });
		this.#setUpload(placeholder, "uploading");
		runs.upload(sessionId, file, name).then(
			({ path }) => this.#uploaded(placeholder, path),
			(error) => {
				if (this.#state.get().uploads.has(placeholder)) this.#setUpload(placeholder, "failed");
				fail(`File upload failed (${name}): ${errorText(error)}`);
			},
		);
		return at;
	}

	#placeholder(name: string) {
		this.#uploadCount += 1;
		return `upload:${this.#uploadCount}:${name}`;
	}

	#setUpload(path: string, status: MentionStatus | undefined) {
		const uploads = new Map(this.#state.get().uploads);
		if (status) uploads.set(path, status);
		else uploads.delete(path);
		this.#set({ uploads });
	}

	/** Points a chip at its file, or deletes the file when the chip is gone. */
	#uploaded(placeholder: string, path: string) {
		const { mentions } = this.#state.get();
		this.#setUpload(placeholder, undefined);
		if (!mentions.some((mention) => mention.path === placeholder)) return this.#deleteUpload(path);
		this.#set({
			mentions: mentions.map((mention) =>
				mention.path === placeholder ? { ...mention, path } : mention,
			),
		});
		this.#edited();
	}

	#deleteUpload(path: string) {
		this.#options.runs.deleteUpload(this.#uploadId, path).catch(() => {});
	}

	/** Drops pictures and renumbers the chips left, so `[Image N]` stays the Nth picture. */
	#dropImages(numbers: readonly number[], cursor: number): number {
		if (!numbers.length) return cursor;
		const { images, mentions } = this.#state.get();
		for (const number of numbers) {
			images[number - 1]?.uploaded.then((path) => path && this.#deleteUpload(path));
		}
		this.#set({ images: images.filter((_, index) => !numbers.includes(index + 1)) });
		let caret = cursor;
		// From the end, so the positions still to visit do not move.
		for (const mention of mentions.toReversed()) {
			const number = imageNumber(mention);
			const shift = numbers.filter((gone) => number !== undefined && gone < number).length;
			if (number === undefined || !shift) continue;
			const { path, label } = imageChip(number - shift);
			const { start, end } = mention;
			this.#splice(start, end, label);
			this.#set({
				mentions: [
					...this.#state.get().mentions,
					{ start, end: start + label.length, path, label },
				].sort((a, b) => a.start - b.start),
			});
			if (end <= caret) caret += label.length - (end - start);
		}
		this.#edited();
		return caret;
	}

	#splice(start: number, end: number, insert: string) {
		const { text, mentions, uploads } = this.#state.get();
		const next = text.slice(0, start) + insert + text.slice(end);
		const moved = reconcileMentions(adjustMentions(mentions, { start, end }, insert.length), next);
		const left = [...uploads].filter(([path]) => moved.some((mention) => mention.path === path));
		this.#set({ text: next, mentions: moved, uploads: new Map(left) });
		this.#edited();
	}

	#set(change: Partial<ComposerState>) {
		this.#state.update((state) => ({ ...state, ...change }));
	}

	/** Saves a change that is not in the text, such as a pick on the new-chat card. */
	noteEdited() {
		this.#edited();
	}

	#edited() {
		this.#dirty = true;
		this.#updatedAt = Math.max(Date.now(), this.#updatedAt + 1);
		clearTimeout(this.#pushTimer);
		this.#pushTimer = setTimeout(() => this.push(), PUSH_DELAY_MS);
	}
}

/** Chips the server can resolve; one that is still uploading has no path yet. */
const readyMentions = ({ mentions, uploads }: ComposerState) =>
	mentions.filter(({ path }) => !uploads.has(path));

/** The pictures as a request carries them: by path when the upload worked, inline otherwise. */
export const attachmentsOf = (images: readonly StagedImage[]): Promise<ImageAttachment[]> =>
	Promise.all(images.map(async (image) => ({ ...inlineImage(image), path: await image.uploaded })));

export const inlineImage = ({ data, mimeType }: ImageAttachment): ImageAttachment => ({
	data,
	mimeType,
});

async function base64(file: Blob): Promise<string> {
	const bytes = new Uint8Array(await file.arrayBuffer());
	let binary = "";
	for (let at = 0; at < bytes.length; at += 0x8000) {
		binary += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
	}
	return btoa(binary);
}
