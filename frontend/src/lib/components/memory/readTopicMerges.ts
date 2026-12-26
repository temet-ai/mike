import { getTopicMerges, type TopicMerge } from '$lib/api/lessonFiling';
import { TOPIC_MERGE_STATUSES } from './topicMergeWords';

/** The pairs of all four statuses in one list. */
export async function readTopicMerges(): Promise<TopicMerge[]> {
	const read = await Promise.all(TOPIC_MERGE_STATUSES.map((status) => getTopicMerges(status)));
	return read.flat();
}
