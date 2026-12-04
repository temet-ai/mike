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
