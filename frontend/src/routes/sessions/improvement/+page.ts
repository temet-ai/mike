import type { PageLoad } from './$types';
import {
	getCorrectionTrend,
	getFinishChecks,
	getImprovementSummary,
	getRepeats,
	listActionEffects,
	listLessonCandidates
} from '$lib/api/improvement';
import { listProposals } from '$lib/api/directiveProposals';

function startAll() {
	return {
		candidates: listLessonCandidates(),
		proposals: listProposals('open'),
		summary: getImprovementSummary(),
		actions: listActionEffects(),
		trend: getCorrectionTrend({ weeks: 8 }),
		repeats: getRepeats({ weeks: 12 }),
		finishChecks: getFinishChecks()
	};
}

export type ImprovementPageData = ReturnType<typeof startAll>;

/**
 * Starts every request and waits for none, so that the page is drawn at once and each part fills in
 * when its own answer arrives. The page reports a failed one; the empty `catch` only keeps a
 * request that fails before the page is drawn from being an unhandled rejection.
 */
export const load: PageLoad = (): ImprovementPageData => {
	const started = startAll();
	for (const answer of Object.values(started)) answer.catch(() => {});
	return started;
};
