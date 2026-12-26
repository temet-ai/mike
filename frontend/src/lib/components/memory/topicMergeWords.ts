import { formatDayClock } from '$lib/components/eval/evalReview';
import { formatRelative } from '$lib/time';
import type {
	TopicMerge,
	TopicMergeFoundBy,
	TopicMergeLesson,
	TopicMergeStatus
} from '$lib/api/lessonFiling';

/** The words of the pairs of topics on the memory page, and which pairs each view holds. */

export type TopicMergeView = 'waiting' | 'merged' | 'apart';

const STATUSES_OF: Record<TopicMergeView, readonly TopicMergeStatus[]> = {
	waiting: ['suggested'],
	merged: ['merged'],
	apart: ['kept_apart', 'undone']
};

/** What the page reads, one call each: together, the newest 200 could leave an old suggestion out. */
export const TOPIC_MERGE_STATUSES: readonly TopicMergeStatus[] = Object.values(STATUSES_OF).flat();

/** The most rows mike gives for one status. */
const MOST_ROWS = 200;

/** The view that `?topics=` names; without a known one, the pairs that wait. */
export function topicMergeViewOf(param: string | null): TopicMergeView {
	return param === 'merged' || param === 'apart' ? param : 'waiting';
}

/** One row for each pair, the one decided last. Between two reads a pair can change its status. */
export function latestRows(...lists: Iterable<TopicMerge>[]): TopicMerge[] {
	const byId = new Map<number, TopicMerge>();
	for (const rows of lists) {
		for (const row of rows) {
			const known = byId.get(row.id);
			if (known && Date.parse(known.decided_at) > Date.parse(row.decided_at)) continue;
			byId.set(row.id, row);
		}
	}
	return [...byId.values()];
}

/** The pairs of one view, newest first. */
export function rowsOfView(rows: readonly TopicMerge[], view: TopicMergeView): TopicMerge[] {
	const when = (row: TopicMerge) =>
		Date.parse(view === 'waiting' ? row.created_at : row.decided_at);
	return rows
		.filter((row) => STATUSES_OF[view].includes(row.status))
		.sort((a, b) => when(b) - when(a) || b.id - a.id);
}

/** Said under a list that mike cut off; null when it is whole. */
export function cutOffLine(rows: readonly TopicMerge[], view: TopicMergeView): string | null {
	const statuses = STATUSES_OF[view];
	const cut = statuses.some(
		(status) => rows.filter((row) => row.status === status).length >= MOST_ROWS
	);
	if (!cut) return null;
	return statuses.length === 1
		? `Only the newest ${MOST_ROWS} are listed.`
		: `Only the newest ${MOST_ROWS} kept apart and the newest ${MOST_ROWS} undone are listed.`;
}

export const EMPTY_VIEW: Record<TopicMergeView, string> = {
	waiting: 'No pair of topics waits for an answer.',
	merged: 'No topics have been merged.',
	apart: 'No pair has been kept apart.'
};

const FOUND: Record<TopicMergeFoundBy, string> = {
	same_name: 'same name, written differently',
	shared_words: 'names share a word',
	meaning: 'lessons are close in meaning'
};

export function lessonsWord(n: number): string {
	return `${n.toLocaleString('en-GB')} ${n === 1 ? 'lesson' : 'lessons'}`;
}

function byWhom(merge: TopicMerge): string {
	return merge.decided_by === 'mike' ? 'by mike' : 'by hand';
}

function sureness(probability: number | null): string | null {
	if (probability === null) return null;
	// 0.29 * 100 is 28.999999999999996.
	const percent = Math.floor(probability * 100 + 1e-9);
	return `${Math.min(99, Math.max(1, percent))}% sure they are the same`;
}

function decidedAt(merge: TopicMerge): string {
	return formatDayClock(merge.decided_at) ?? merge.decided_at;
}

function lessonsOfBoth(merge: TopicMerge): string {
	if (merge.from_lessons === 1 && merge.to_lessons === 1) return '1 lesson each';
	return `${merge.from_lessons.toLocaleString('en-GB')} and ${lessonsWord(merge.to_lessons)}`;
}

/** The word between the two names in a pair's header. */
export function betweenTopics(merge: TopicMerge): string {
	return merge.status === 'merged' ? 'merged into' : 'and';
}

/** The line under a pair's names. */
export function factsLine(merge: TopicMerge, project: string, now: number = Date.now()): string {
	const facts = {
		suggested: () => [
			lessonsOfBoth(merge),
			FOUND[merge.found_by] ?? merge.found_by,
			sureness(merge.probability),
			formatRelative(merge.created_at, now)
		],
		merged: () => [
			`merged ${byWhom(merge)}`,
			`${lessonsWord(merge.lessons)} moved`,
			sureness(merge.probability),
			decidedAt(merge)
		],
		kept_apart: () => [`kept apart ${byWhom(merge)}`, decidedAt(merge)],
		undone: () => [`merge undone ${byWhom(merge)}`, decidedAt(merge)]
	}[merge.status]();
	return [project, ...facts].filter((part) => part !== null).join(' · ');
}

function movedOver(merge: TopicMerge): string {
	if (merge.lessons === 0) return 'No lesson moved.';
	return `${lessonsWord(merge.lessons)} moved to ${merge.to_topic}.`;
}

function wentBack(merge: TopicMerge): string {
	if (merge.lessons === 0) return `No lesson went back to ${merge.from_topic}.`;
	return `${lessonsWord(merge.lessons)} went back to ${merge.from_topic}.`;
}

/** What was decided about a pair, by whom and when; null while it waits. */
export function decidedSentence(merge: TopicMerge): string | null {
	const how = `${byWhom(merge)} on ${decidedAt(merge)}.`;
	if (merge.status === 'merged') return `Merged ${how} ${movedOver(merge)}`;
	if (merge.status === 'kept_apart') return `Kept apart ${how} No lesson moved.`;
	if (merge.status === 'undone') return `Merge undone ${how} ${wentBack(merge)}`;
	return null;
}

/** What the answer just given did. `before` is the pair as it was when the button was pressed. */
export function resultSentence(before: TopicMerge, after: TopicMerge): string {
	if (after.status === 'merged') return `Merged by hand. ${movedOver(after)}`;
	if (after.status === 'kept_apart') return 'Kept apart. No lesson moved.';
	const stayed = before.status === 'merged' && after.lessons < before.lessons;
	if (!stayed) return `Merge undone. ${wentBack(after)}`;
	const from = after.from_topic;
	return after.lessons === 0
		? `Merge undone. No lesson went back to ${from}: all have been filed elsewhere since.`
		: `Merge undone. ${after.lessons} of ${lessonsWord(before.lessons)} went back to ${from}; the rest have been filed elsewhere since.`;
}

export interface TopicMergeAnswer {
	together: boolean;
	label: string;
	/** What pressing it does. */
	does: string;
}

function whatMergingMoves(merge: TopicMerge): string {
	const { from_topic: from, to_topic: to, from_lessons: n } = merge;
	if (n === 0) return `${from} has no lesson left to move.`;
	if (n === 1) return `The one lesson of ${from} moves to ${to}.`;
	return merge.status === 'undone'
		? `The lessons of ${from} move to ${to}.`
		: `The ${lessonsWord(n)} of ${from} move to ${to}.`;
}

/** The answers a pair takes now: two while it waits, and after that the way back. */
export function answersOf(merge: TopicMerge): TopicMergeAnswer[] {
	if (merge.status === 'merged') {
		return [
			{
				together: false,
				label: 'Undo the merge',
				does: `The lessons that moved go back to ${merge.from_topic}, and mike does not merge the two again.`
			}
		];
	}
	const same = { together: true, label: 'Same topic', does: whatMergingMoves(merge) };
	if (merge.status !== 'suggested') return [same];
	return [
		same,
		{
			together: false,
			label: 'Different topics',
			does: 'No lesson moves, and mike does not suggest this pair again.'
		}
	];
}

/** The status an answer gives a pair. */
export function statusAfter(merge: TopicMerge, together: boolean): TopicMergeStatus {
	if (together) return 'merged';
	return merge.status === 'merged' ? 'undone' : 'kept_apart';
}

/** The lessons on each side. A lesson that a merge brought over stands with the topic it came from. */
export function lessonsBySide(
	merge: TopicMerge,
	lessons: readonly TopicMergeLesson[]
): { from: TopicMergeLesson[]; to: TopicMergeLesson[] } {
	const cameFrom = (lesson: TopicMergeLesson) => lesson.moved || lesson.topic === merge.from_topic;
	return {
		from: lessons.filter(cameFrom),
		to: lessons.filter((lesson) => !cameFrom(lesson))
	};
}

/** From this many lessons on, a side is long enough to scroll. */
const LONG_SIDE = 6;

/**
 * The sides in the order they are drawn, and whether one stands above the other: a long side beside one
 * with hardly any lessons would leave that column empty. Only the numbers count, which no answer changes.
 */
export function sidesDrawn(
	from: number,
	to: number
): { order: readonly ['from' | 'to', 'from' | 'to']; stacked: boolean } {
	const [short, long] = from <= to ? [from, to] : [to, from];
	const stacked = long >= LONG_SIDE && long >= 3 * short;
	return { order: stacked && from > to ? ['to', 'from'] : ['from', 'to'], stacked };
}

/** What a column holds: a topic's lessons, or once the two are merged, where they came from. */
export function sideName(merge: TopicMerge, side: 'from' | 'to'): string {
	const topic = side === 'from' ? merge.from_topic : merge.to_topic;
	if (merge.status !== 'merged') return topic;
	return side === 'from' ? `Moved from ${topic}` : `Already in ${topic}`;
}

/** Said in a column that has no lessons. */
export function emptySide(merge: TopicMerge, side: 'from' | 'to'): string {
	if (merge.status !== 'merged') return 'No active lesson has this topic now.';
	if (side === 'to') return 'No lesson had this topic before the merge.';
	return merge.lessons > 0
		? 'The lessons that moved are no longer active.'
		: 'No active lesson has this topic now.';
}
