import type { RejectReason } from '$lib/api/improvement';
import type { ReasonChoice } from './ReasonChoices.svelte';

export const REJECT_LABEL = 'Why reject it?';

/** The last way to reject, `other`: the person says why, or leaves it empty. */
export const REJECT_NOTE = {
	label: 'Something else',
	placeholder: 'Say why (optional)',
	send: 'Reject'
};

/** Why a waiting lesson can be rejected. A lesson from a session's own find corrected nobody. */
export function rejectReasons(isFind: boolean): ReasonChoice<RejectReason>[] {
	return [
		{
			value: 'not_a_correction',
			text: isFind ? 'Nothing was left out here' : "This wasn't something I was correcting"
		},
		{ value: 'too_specific', text: 'Too specific to be a general rule' },
		{ value: 'wrong', text: 'Just wrong' },
		{ value: 'only_a_status', text: 'Only describes how things were that day' },
		{ value: 'duplicate', text: 'Another lesson already says it' }
	];
}
