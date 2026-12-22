import type { PageLoad } from './$types';
import {
	getCorrectionTrend,
	getFinishChecks,
	getImprovementSummary,
	getRepeats,
	listActionEffects,
	listLessonCandidates
} from '$lib/api/improvement';
import type {
	ActionEffectItem,
	FinishChecksResponse,
	ImprovementSummary,
	LessonCandidate,
	RepeatsResponse,
	TrendResponse
} from '$lib/api/improvement';
import { listProposals } from '$lib/api/directiveProposals';
import type { DirectiveProposal } from '$lib/api/directiveProposals';

export interface ImprovementPageData {
	candidates: LessonCandidate[] | null;
	candidatesError: string | null;
	proposals: DirectiveProposal[] | null;
	proposalsError: string | null;
	summary: ImprovementSummary | null;
	summaryError: string | null;
	actions: ActionEffectItem[] | null;
	actionsError: string | null;
	trend: TrendResponse | null;
	trendError: string | null;
	repeats: RepeatsResponse | null;
	repeatsError: string | null;
	finishChecks: FinishChecksResponse | null;
	finishChecksError: string | null;
}

function errorMessage(reason: unknown): string {
	return reason instanceof Error ? reason.message : String(reason);
}

export const load: PageLoad = async (): Promise<ImprovementPageData> => {
	const [
		candidatesResult,
		proposalsResult,
		summaryResult,
		actionsResult,
		trendResult,
		repeatsResult,
		finishChecksResult
	] = await Promise.allSettled([
		listLessonCandidates(),
		listProposals('open'),
		getImprovementSummary(),
		listActionEffects(),
		getCorrectionTrend({ weeks: 8 }),
		getRepeats({ weeks: 12 }),
		getFinishChecks()
	]);

	return {
		candidates: candidatesResult.status === 'fulfilled' ? candidatesResult.value.candidates : null,
		candidatesError:
			candidatesResult.status === 'rejected' ? errorMessage(candidatesResult.reason) : null,
		proposals: proposalsResult.status === 'fulfilled' ? proposalsResult.value.proposals : null,
		proposalsError:
			proposalsResult.status === 'rejected' ? errorMessage(proposalsResult.reason) : null,
		summary: summaryResult.status === 'fulfilled' ? summaryResult.value : null,
		summaryError: summaryResult.status === 'rejected' ? errorMessage(summaryResult.reason) : null,
		actions: actionsResult.status === 'fulfilled' ? actionsResult.value.actions : null,
		actionsError: actionsResult.status === 'rejected' ? errorMessage(actionsResult.reason) : null,
		trend: trendResult.status === 'fulfilled' ? trendResult.value : null,
		trendError: trendResult.status === 'rejected' ? errorMessage(trendResult.reason) : null,
		repeats: repeatsResult.status === 'fulfilled' ? repeatsResult.value : null,
		repeatsError: repeatsResult.status === 'rejected' ? errorMessage(repeatsResult.reason) : null,
		finishChecks: finishChecksResult.status === 'fulfilled' ? finishChecksResult.value : null,
		finishChecksError:
			finishChecksResult.status === 'rejected' ? errorMessage(finishChecksResult.reason) : null
	};
};
