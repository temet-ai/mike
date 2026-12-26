import type { DeclineReason } from '$lib/api/proposals';
import type { ReasonChoice } from '$lib/components/improvement/ReasonChoices.svelte';

export const DECLINE_LABEL = 'Decline, because it is';

/** Each text ends both "Decline, because it is" and "Declined because it is". */
export const DECLINE_REASONS: readonly ReasonChoice<DeclineReason>[] = [
	{ value: 'duplicate', text: 'already said elsewhere' },
	{ value: 'wrong_home', text: 'not for this file' },
	{ value: 'wording', text: 'badly worded' },
	{ value: 'not_useful', text: 'not worth having' }
];

/** The outcome of a declined proposal. The API does not give the reason back after a reload. */
export function declinedOutcome(reason: DeclineReason | null): string {
	const said = DECLINE_REASONS.find((r) => r.value === reason);
	return `Declined${said ? ` because it is ${said.text}` : ''}. It stays a lesson and is not added to any file.`;
}
