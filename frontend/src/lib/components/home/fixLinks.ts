import type { ResolvedPathname } from '$app/types';
import { resolveAppPath } from '$lib/resolveHref';

export type FixSegment =
	| { kind: 'text'; text: string }
	| { kind: 'link'; text: string; href: string; external: true }
	| { kind: 'link'; text: string; href: ResolvedPathname; external: false };

const LINK = /https?:\/\/[^\s]+|(?<=^|\s)\/[a-z][\w\-/]*/g;
const TRAILING = /(?<![.,;:)])[.,;:)]+$/;
/** A path on the machine's disk, not a page of this app. */
const DISK_PATH = /^\/(?:mnt|home|usr|var|tmp|etc|opt|root|srv)(?:\/|$)/;

function push(segments: FixSegment[], text: string) {
	if (text) segments.push({ kind: 'text', text });
}

export function fixSegments(fix: string): FixSegment[] {
	const segments: FixSegment[] = [];
	let cursor = 0;
	for (const match of fix.matchAll(LINK)) {
		const raw = match[0];
		const start = match.index ?? 0;
		const href = raw.replace(TRAILING, '');
		if (DISK_PATH.test(href)) continue;
		push(segments, fix.slice(cursor, start));
		segments.push(
			href.startsWith('http')
				? { kind: 'link', text: href, href, external: true }
				: { kind: 'link', text: href, href: resolveAppPath(href), external: false }
		);
		cursor = start + href.length;
	}
	push(segments, fix.slice(cursor));
	return segments;
}

/** The first sentence of a fix, as the one action a notice names. */
export function shortFix(fix: string): string {
	const first = fix.split(/\.\s|;\s/)[0] ?? fix;
	return first
		.replace(/(?<!\s)\s+by hand/, '')
		.replace(/(?<!\s)\s+in \/(?:[^\s/]*\/)*([\w-]+)/, ' in $1')
		.replace(/(?<!\s)\s+(to see the failure|for the full report)\.?$/, '')
		.replace(/\.$/, '');
}
