import { plainPreview } from '$lib/markdown/simpleMarkdown';

const SAYS_ENOUGH = 90;

/**
 * The opening lines of a text for the closed row that stands for it, each whole and without
 * markdown marks: the first line, and the next ones while so little has been said that the row
 * would not tell what it is about ("Two things were missing.").
 */
export function firstLines(text: string): string[] {
	const lines: string[] = [];
	let said = 0;
	for (const line of text.split('\n')) {
		if (said >= SAYS_ENOUGH) break;
		const plain = plainPreview(line);
		if (plain === '') continue;
		lines.push(plain);
		said += plain.length;
	}
	return lines;
}
