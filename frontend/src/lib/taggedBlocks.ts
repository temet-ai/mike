export interface TaggedBlock {
	from: number;
	to: number;
	attributes: string;
	body: string;
	/** False when the text ends before the closing tag; the body is then everything that follows. */
	closed: boolean;
}

/**
 * Every `<name …>…</name>` block in a text, in order. The text comes from other sessions and can
 * be long, so it is read once from front to back.
 */
export function taggedBlocks(text: string, name: string): TaggedBlock[] {
	const blocks: TaggedBlock[] = [];
	const opening = `<${name}`;
	const closing = `</${name}>`;
	let from = text.indexOf(opening);
	while (from !== -1) {
		const nameEnd = from + opening.length;
		if (!/[\s>]/.test(text.charAt(nameEnd))) {
			from = text.indexOf(opening, nameEnd);
			continue;
		}
		const tagEnd = text.indexOf('>', nameEnd);
		if (tagEnd === -1) break;
		const closedAt = text.indexOf(closing, tagEnd + 1);
		const closed = closedAt !== -1;
		const bodyEnd = closed ? closedAt : text.length;
		const to = closed ? closedAt + closing.length : text.length;
		blocks.push({
			from,
			to,
			attributes: text.slice(nameEnd, tagEnd),
			body: text.slice(tagEnd + 1, bodyEnd),
			closed
		});
		if (!closed) break;
		from = text.indexOf(opening, to);
	}
	return blocks;
}

/** A text without the given parts of it, which are in order and do not overlap. */
export function withoutParts(text: string, parts: { from: number; to: number }[]): string {
	let kept = '';
	let from = 0;
	for (const part of parts) {
		kept += text.slice(from, part.from);
		from = part.to;
	}
	return kept + text.slice(from);
}
