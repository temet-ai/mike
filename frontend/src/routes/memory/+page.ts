import type { PageLoad } from './$types';
import { getLatestConsolidationRuns, getMemoryDecisions } from '$lib/api/memoryDecisions';
import type { ConsolidationRun, ConsolidationAction, Paged } from '$lib/api/memoryDecisions';
import { getLessonRelations, getLessonOutcomes } from '$lib/api/memoryFeedback';
import type { LessonRelation, LessonOutcomeSummary } from '$lib/api/memoryFeedback';
import type { TopicMerge } from '$lib/api/lessonFiling';
import { readTopicMerges } from '$lib/components/memory/readTopicMerges';
import { getFleetProjects } from '$lib/fleet/api';
import type { FleetProjectSummary } from '$lib/fleet/types';
import { DECISIONS_PER_PAGE, RELATIONS_PER_PAGE } from '$lib/components/memory/listPages';

export interface MemoryPageData {
	runs: ConsolidationRun[] | null;
	runsLoadError: string | null;
	decisions: Paged<ConsolidationAction> | null;
	decisionsLoadError: string | null;
	relations: Paged<LessonRelation> | null;
	relationsLoadError: string | null;
	topicMerges: TopicMerge[] | null;
	topicMergesLoadError: string | null;
	lessonOutcomes: LessonOutcomeSummary[] | null;
	lessonOutcomesLoadError: string | null;
	projects: FleetProjectSummary[] | null;
	projectsLoadError: string | null;
	nextNightlyAt: string | null;
}

function errorMessage(reason: unknown): string {
	return reason instanceof Error ? reason.message : String(reason);
}

export const load: PageLoad = async (): Promise<MemoryPageData> => {
	const [
		runsResult,
		decisionsResult,
		relationsResult,
		topicMergesResult,
		outcomesResult,
		projectsResult
	] = await Promise.allSettled([
		getLatestConsolidationRuns(),
		getMemoryDecisions({ limit: DECISIONS_PER_PAGE }),
		getLessonRelations({ limit: RELATIONS_PER_PAGE }),
		readTopicMerges(),
		getLessonOutcomes(),
		getFleetProjects()
	]);

	const runs = runsResult.status === 'fulfilled' ? runsResult.value.runs : null;
	const nextNightlyAt = runsResult.status === 'fulfilled' ? runsResult.value.nextNightlyAt : null;
	const runsLoadError = runsResult.status === 'rejected' ? errorMessage(runsResult.reason) : null;

	const decisions = decisionsResult.status === 'fulfilled' ? decisionsResult.value : null;
	const decisionsLoadError =
		decisionsResult.status === 'rejected' ? errorMessage(decisionsResult.reason) : null;

	const relations = relationsResult.status === 'fulfilled' ? relationsResult.value : null;
	const relationsLoadError =
		relationsResult.status === 'rejected' ? errorMessage(relationsResult.reason) : null;

	const topicMerges = topicMergesResult.status === 'fulfilled' ? topicMergesResult.value : null;
	const topicMergesLoadError =
		topicMergesResult.status === 'rejected' ? errorMessage(topicMergesResult.reason) : null;

	const lessonOutcomes = outcomesResult.status === 'fulfilled' ? outcomesResult.value : null;
	const lessonOutcomesLoadError =
		outcomesResult.status === 'rejected' ? errorMessage(outcomesResult.reason) : null;

	const projects = projectsResult.status === 'fulfilled' ? projectsResult.value : null;
	const projectsLoadError =
		projectsResult.status === 'rejected' ? errorMessage(projectsResult.reason) : null;

	return {
		runs,
		runsLoadError,
		decisions,
		decisionsLoadError,
		relations,
		relationsLoadError,
		topicMerges,
		topicMergesLoadError,
		lessonOutcomes,
		lessonOutcomesLoadError,
		projects,
		projectsLoadError,
		nextNightlyAt
	};
};
