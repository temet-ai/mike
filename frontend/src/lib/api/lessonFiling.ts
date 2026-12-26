import { invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';
import { sendJson } from './sendJson';

/**
 * Client for how lessons are filed: under which topic, for whom, and which topics are one. Wire shapes
 * follow crates/mike-lessons/src/api/lesson_filing.rs.
 */

export type TopicMergeStatus = 'suggested' | 'merged' | 'kept_apart' | 'undone';
export type TopicMergeFoundBy = 'same_name' | 'shared_words' | 'meaning';

export interface TopicMerge {
	id: number;
	project_id: number;
	from_topic: string;
	to_topic: string;
	status: TopicMergeStatus;
	found_by: TopicMergeFoundBy;
	probability: number | null;
	/** How many lessons the last decision moved: over, or back when it was undone. */
	lessons: number;
	decided_by: string;
	created_at: string;
	decided_at: string;
	project_path: string;
	/** Lessons placed in a skill that have each topic now: those a merge would move. */
	from_lessons: number;
	to_lessons: number;
}

export interface TopicMergeLesson {
	id: number;
	topic: string;
	kind: string;
	text: string;
	created_at: string;
	/** A finished merge brought it over from the other topic. */
	moved: boolean;
}

export type LessonAudience = 'operator' | 'any';

export interface LessonFiling {
	topic?: string;
	audience?: LessonAudience;
}

export interface LessonFiled {
	id: number;
	/** The topic as mike writes it, or null when only the audience was sent. */
	topic: string | null;
	audience: LessonAudience | null;
}

export type LessonChangeField = 'text' | 'topic' | 'audience' | 'placement' | 'archived';

export interface LessonChange {
	id: number;
	field: LessonChangeField;
	old_value: string | null;
	new_value: string | null;
	lesson_revision: number;
	/** Who or what changed it, as a code. Null when the writer did not say. */
	cause: string | null;
	attempt_id: string | null;
	changed_at: string;
}

function lessonsHaveChanged(): void {
	void invalidateApiCache('/api/lessons');
}

export function getTopicMerges(status?: TopicMergeStatus): Promise<TopicMerge[]> {
	return sendJson('GET', `/api/lessons/topic-merges${status ? `?status=${status}` : ''}`);
}

/** The lessons of both topics in full, those of `from_topic` first. */
export function getTopicMergeLessons(id: number): Promise<TopicMergeLesson[]> {
	return sendJson('GET', `/api/lessons/topic-merges/${id}/lessons`);
}

/** `together` moves the lessons of `from_topic` to `to_topic`; false keeps the two apart, or undoes a merge. */
export async function decideTopicMerge(id: number, together: boolean): Promise<TopicMerge> {
	const decided = await sendJson<TopicMerge>('POST', `/api/lessons/topic-merges/${id}/decision`, {
		together
	});
	lessonsHaveChanged();
	return decided;
}

export async function fileLesson(id: number, filing: LessonFiling): Promise<LessonFiled> {
	const filed = await sendJson<LessonFiled>('POST', `/api/lessons/${id}/filing`, filing);
	lessonsHaveChanged();
	return filed;
}

export function getLessonChanges(id: number): Promise<LessonChange[]> {
	return sendJson('GET', `/api/lessons/${id}/changes`);
}
