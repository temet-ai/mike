import { taggedBlocks, withoutParts } from '$lib/taggedBlocks';

const TITLE_GEN_ENVELOPE_RE = /^\s*<session>([\s\S]*)<\/session>[\s\S]*$/;

const RELAY_ENVELOPE_RE =
	/^\s*<(teammate-message|agent-message)\b[^>]*>([\s\S]*?)(?:<\/\1>[\s\S]*)?$/;

/**
 * A text without its tags. A tag runs from "<" or "</" and a name to the next ">". A name whose
 * letters run on into a digit or "_" is no tag: `Vec<u8>` and `<session_uuid>` stay. What stands
 * on both sides of a tag comes together once the tag is gone, so each start is looked for in the
 * text kept so far: `<<b>i>` leaves nothing.
 */
function withoutTags(text: string): string {
	const kept: string[] = [];
	let tagStart = -1;
	let inName = false;
	for (const char of text) {
		const letter = /[a-z]/i.test(char);
		if (tagStart === -1 && letter) {
			const bracket = kept.at(-1) === '/' ? kept.length - 2 : kept.length - 1;
			inName = kept[bracket] === '<';
			if (inName) tagStart = bracket;
		} else if (tagStart !== -1 && char === '>') {
			kept.length = tagStart;
			tagStart = -1;
			continue;
		} else if (inName && !letter) {
			inName = false;
			if (/[0-9_]/.test(char)) tagStart = -1;
		}
		kept.push(char);
	}
	return kept.join('');
}

/**
 * A prompt that begins with a harness `<system-reminder>` wrapper: the text after the
 * reminder when the operator typed any, else the relayed message inside it, else the
 * reminder's own text with its tags removed.
 */
function unwrapReminder(raw: string): string {
	const reminders = taggedBlocks(raw, 'system-reminder');
	const after = withoutParts(raw, reminders).trim();
	if (after.length > 0) return after;
	const inner = reminders.map((reminder) => reminder.body).join('\n');
	const relayed = taggedBlocks(inner, 'cross-session-message')[0]?.body;
	return withoutTags(relayed ?? inner).trim();
}

const BARE_TAG_RE =
	/<(?:(\/)[a-z][a-z0-9-]*(?::[a-z][a-z0-9-]*)?|[a-z][a-z0-9-]*(?::[a-z][a-z0-9-]*)?(\s*\/)?)>/g;

/**
 * A prompt without the blocks the harness wrote into it: everything from an opening tag to the
 * next closing tag, and every empty tag. An opening tag that nothing closes stays as it is.
 */
export function withoutTaggedText(prompt: string): string {
	const text = withoutParts(
		prompt,
		taggedBlocks(prompt, 'system-reminder').filter((reminder) => reminder.closed)
	);
	const cuts: { from: number; to: number }[] = [];
	let opened: { from: number; cutsBefore: number } | null = null;
	for (const tag of text.matchAll(BARE_TAG_RE)) {
		const to = tag.index + tag[0].length;
		if (tag[2] !== undefined) {
			cuts.push({ from: tag.index, to });
		} else if (tag[1] === undefined) {
			opened ??= { from: tag.index, cutsBefore: cuts.length };
		} else if (opened !== null) {
			cuts.length = opened.cutsBefore;
			cuts.push({ from: opened.from, to });
			opened = null;
		}
	}
	return withoutParts(text, cuts);
}

export function operatorPromptText(raw: string | null | undefined): string {
	if (typeof raw !== 'string') return '';
	const titled = TITLE_GEN_ENVELOPE_RE.exec(raw)?.[1];
	if (titled !== undefined) return titled.trim();
	if (/^\s*<system-reminder\b/.test(raw)) return unwrapReminder(raw);
	const relayed = RELAY_ENVELOPE_RE.exec(raw)?.[2];
	return (relayed ?? raw).trim();
}

/** The loader line a skill start puts first in a prompt: "Base directory for this skill: <path>". */
const SKILL_LOADER_RE = /^\s*Base directory for this skill:\s*(\S[^\n]*)/;

/** Lines the harness wrote into a first prompt (a command, a reminder), never the operator. */
const HARNESS_LINE_RE = /^\s*(<command-|<system-reminder)/;

/** A leading Markdown heading marker: "# Plain writing" reads "Plain writing". */
const HEADING_MARK_RE = /^\s*#{1,6}\s+/;

/** The longest a prompt headline runs before it is cut at a word break and ends in "…". */
export const HEADLINE_MAX_CHARS = 80;

/** A sentence ends at ".", "!" or "?" followed by a space; "e.g." and "v1.2" do not end one. */
const SENTENCE_END_RE = /^(.*?[^\s.][.!?])\s/;

/** A shorter lead is an abbreviation ("e.g.", "No."), not a whole sentence. */
const MIN_SENTENCE_CHARS = 12;

/** Backticks mark code in a prompt; a name never shows them. */
const BACKTICK_RE = /`+/g;

/** The first sentence of a line, or its first ~80 characters at a word break ending in "…". */
function shortenLine(line: string): string {
	const text = line.replace(BACKTICK_RE, '').replace(/\s+/g, ' ').trim();
	const first = SENTENCE_END_RE.exec(`${text} `)?.[1];
	const sentence = first !== undefined && first.length >= MIN_SENTENCE_CHARS ? first : text;
	if (sentence.length <= HEADLINE_MAX_CHARS) return sentence;
	const cut = sentence.slice(0, HEADLINE_MAX_CHARS + 1);
	const space = cut.lastIndexOf(' ');
	const head =
		space > HEADLINE_MAX_CHARS / 2 ? cut.slice(0, space) : cut.slice(0, HEADLINE_MAX_CHARS);
	return `${head.replace(/[\s.,;:!?-]+$/, '')}…`;
}

/**
 * What an unnamed session is called from its first prompt, or '' when the prompt names nothing.
 * A skill start ("Base directory for this skill: <path>") is named after the skill's folder
 * ("plain-writing skill") because the text under the loader is the skill's own body, not the
 * operator's words. Otherwise the first sentence of the first line the operator wrote, without
 * a heading marker or backticks, cut at a word break near 80 characters ("…") when longer.
 */
export function promptHeadline(raw: string | null | undefined): string {
	if (typeof raw !== 'string') return '';
	const skill = SKILL_LOADER_RE.exec(raw)?.[1];
	if (skill !== undefined) {
		const folder = skill.trim().split('/').filter(Boolean).pop();
		return folder ? `${folder} skill` : '';
	}
	const line = operatorPromptText(raw)
		.split('\n')
		.find((l) => l.trim().length > 0 && !HARNESS_LINE_RE.test(l));
	return shortenLine((line ?? '').replace(HEADING_MARK_RE, ''));
}
