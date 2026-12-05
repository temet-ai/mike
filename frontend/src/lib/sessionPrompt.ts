const TITLE_GEN_ENVELOPE_RE = /^\s*<session>([\s\S]*)<\/session>[\s\S]*$/;

const RELAY_ENVELOPE_RE =
	/^\s*<(teammate-message|agent-message)\b[^>]*>([\s\S]*?)(?:<\/\1>[\s\S]*)?$/;

const REMINDER_BLOCK_RE = /<system-reminder\b[^>]*>([\s\S]*?)(?:<\/system-reminder>|$)/g;
const CROSS_SESSION_RE = /<cross-session-message\b[^>]*>([\s\S]*?)(?:<\/cross-session-message>|$)/;
const ANY_TAG_RE = /<\/?[a-z][a-z-]*\b[^>]*>/gi;

/**
 * A prompt that begins with a harness `<system-reminder>` wrapper: the text after the
 * reminder when the operator typed any, else the relayed message inside it, else the
 * reminder's own text with its tags removed.
 */
function unwrapReminder(raw: string): string {
	const after = raw.replace(REMINDER_BLOCK_RE, '').trim();
	if (after.length > 0) return after;
	const inner = [...raw.matchAll(REMINDER_BLOCK_RE)].map((m) => m[1] ?? '').join('\n');
	const relayed = CROSS_SESSION_RE.exec(inner)?.[1];
	return (relayed ?? inner).replace(ANY_TAG_RE, '').trim();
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

/**
 * What an unnamed session is called from its first prompt, or '' when the prompt names nothing.
 * A skill start ("Base directory for this skill: <path>") is named after the skill's folder
 * ("plain-writing skill") because the text under the loader is the skill's own body, not the
 * operator's words. Otherwise the first line the operator wrote, without a heading marker.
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
	return (line ?? '').replace(HEADING_MARK_RE, '').trim();
}
