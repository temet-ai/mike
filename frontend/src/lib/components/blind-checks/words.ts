import type { BlindState } from '$lib/api/blindChecks';

/** The start of every line to type. The answer follows after one space. */
export function lineStart(number: number): string {
	return `blind check ${number}:`;
}

const DELAY = 'mike sees your reply a few seconds after Claude has answered it.';
const LEARNS_NOTHING = 'mike learns nothing from this check.';

/** Reasons after which no reply to this check can count any more. */
const FINAL = ['not_independent', 'answered_twice'];

const NOT_STORED: Record<string, string> = {
	not_an_answer:
		'The word after the colon is not one of the answers. Type one of the lines above exactly as it stands.',
	more_than_the_answer:
		'The message held more than the reply. Type the line alone, as a message of its own.',
	pasted: 'The line was pasted. Type it by hand.',
	before_the_page_opened:
		'The reply came before this page first showed the facts. Read them, then type the line again.',
	author_unknown: 'mike could not tell that you typed the reply. Type the line again by hand.',
	not_independent:
		"mike's answer was shown on the Decisions page, or the session read this check. This check can no longer count.",
	answered_twice: `You typed two different answers. Neither counts, and ${LEARNS_NOTHING}`
};
const NOT_STORED_OTHER =
	'mike could not count the reply. Type one of the lines above by hand, as a message of its own.';

const TAKEN_BACK: Record<string, string> = {
	answered_twice: `You typed two different answers. Neither counts, and ${LEARNS_NOTHING}`,
	not_independent: `mike's answer was shown on the Decisions page, or the session read this check. ${LEARNS_NOTHING}`,
	author_unknown: `mike can no longer tell that you typed the reply. ${LEARNS_NOTHING}`,
	not_the_same_reply: `The message with your reply has changed since. ${LEARNS_NOTHING}`,
	left_out: `The decision is now left out of what mike learns from. ${LEARNS_NOTHING}`,
	pasted: `The reply turned out to be pasted. ${LEARNS_NOTHING}`
};
const TAKEN_BACK_OTHER = `The reply no longer counts as an answer. ${LEARNS_NOTHING}`;

const known = (words: Record<string, string>, why: string | null): string | undefined =>
	why !== null && Object.hasOwn(words, why) ? words[why] : undefined;

/** Whether a new reply can still count. */
export function isOpen(state: BlindState | null): boolean {
	if (state === null || state.state === 'waiting') return true;
	return state.state === 'unknown' && !FINAL.includes(state.why ?? '');
}

/** What the state is called, also in front of the tab title. */
export function stateTitle(state: BlindState): string {
	switch (state.state) {
		case 'waiting':
			return 'Waiting for your reply';
		case 'stored':
			return 'Stored';
		case 'unknown':
			return 'Not stored';
		case 'taken_back':
			return 'Taken back';
		case 'closed':
			return 'Closed';
	}
}

/** What the state means for the reader, one sentence or group of them to a line. `closes` is the last moment for a reply. */
export function stateLines(state: BlindState, closes: string): string[] {
	switch (state.state) {
		case 'waiting':
			return [
				DELAY,
				`You can close this page. mike looks for the reply until ${closes.replaceAll(' ', '\u00a0')}.`
			];
		case 'stored':
			return [
				'The decision shows what mike answered. Until you open it, a different reply cancels yours. After that, a new reply changes nothing.'
			];
		case 'unknown': {
			const text = known(NOT_STORED, state.why) ?? NOT_STORED_OTHER;
			return isOpen(state) ? [text, DELAY] : [text];
		}
		case 'taken_back':
			return [known(TAKEN_BACK, state.why) ?? TAKEN_BACK_OTHER];
		case 'closed':
			return [
				'The 7 days are over, the session has ended, or the session or the decision may no longer be used. Replies no longer count.'
			];
	}
}
