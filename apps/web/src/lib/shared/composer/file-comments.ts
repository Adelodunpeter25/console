const OPEN = '<file_comment path="';
const CLOSE = "</file_comment>";
const BLOCK = /<file_comment path="(.*?)" lines="(.*?)">(.*?)<\/file_comment>/sy;

export type FileCommentRef = { path: string; lines: string; text: string };

/** The block the agent receives for one comment. */
export const formatFileComment = ({ path, lines, text }: FileCommentRef) =>
	`${OPEN}${path.replaceAll('"', "&quot;")}" lines="${lines}">\n${text}\n${CLOSE}`;

/** Splits a message into the person's own text and the comment blocks in it. */
export function splitFileComments(content: string): { text: string; comments: FileCommentRef[] } {
	const comments: FileCommentRef[] = [];
	let text = "";
	let from = 0;
	for (;;) {
		const start = content.indexOf(OPEN, from);
		if (start < 0) break;
		BLOCK.lastIndex = start;
		const match = BLOCK.exec(content);
		if (!match) break;
		text += content.slice(from, start);
		comments.push({
			path: match[1].replaceAll("&quot;", '"'),
			lines: match[2],
			text: match[3].replace(/^\n+|\n+$/g, ""),
		});
		from = start + match[0].length;
	}
	return { text: (text + content.slice(from)).trim(), comments };
}
