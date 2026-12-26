import type { HeldComparison, HeldSide } from '$lib/api/decisions';

const side = (assigned: number, measured: number, sessions: number, yes: number): HeldSide => ({
	assigned,
	measured,
	sessions,
	yes,
	rate: measured === 0 ? null : yes / measured
});

const MEANINGS = {
	did_it: 'The session ran a command or tool that the lesson orders.',
	broke_it: 'The session ran a command or tool that the lesson bans.',
	did_it_later: 'It ran what the lesson orders after the window, before its context ended.'
};

function compared(
	scope: string,
	measure: keyof typeof MEANINGS,
	sent: HeldSide,
	kept_back: HeldSide,
	change: Partial<HeldComparison> = {}
): HeldComparison {
	const difference = (sent.rate ?? 0) - (kept_back.rate ?? 0);
	return {
		scope,
		measure,
		meaning: MEANINGS[measure],
		sent,
		kept_back,
		difference,
		low: difference - 0.2,
		high: difference + 0.2,
		uneven_loss: false,
		finding: 'too_few_sessions',
		...change
	};
}

/** The first weeks: a few draws, too few to compare. */
export function heldFixture(): HeldComparison[] {
	return [
		compared('all', 'broke_it', side(4, 4, 4, 0), side(6, 5, 5, 1)),
		compared('all', 'did_it', side(15, 12, 11, 9), side(18, 17, 14, 6)),
		compared('all', 'did_it_later', side(15, 7, 6, 2), side(18, 9, 8, 1)),
		compared('asked by a person', 'did_it', side(9, 8, 7, 6), side(10, 10, 8, 4))
	];
}

/** Enough sessions to say something, for better or worse. */
export function heldLaterFixture(): HeldComparison[] {
	return [
		compared('all', 'did_it', side(80, 72, 61, 54), side(90, 84, 70, 42), {
			low: 0.1,
			high: 0.4,
			finding: 'more_when_sent'
		}),
		compared('all', 'broke_it', side(40, 38, 33, 0), side(44, 20, 31, 1), {
			low: -0.12,
			high: 0.02,
			uneven_loss: true,
			finding: 'no_difference_shown'
		})
	];
}
