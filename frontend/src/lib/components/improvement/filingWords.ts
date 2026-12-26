import type { LessonFiledAs } from '$lib/api/improvement';
import type {
	LessonAudience,
	LessonChange,
	LessonFiled,
	LessonFiling
} from '$lib/api/lessonFiling';

/** The words of the Filing part of the lesson page: who gets a lesson, and what changed that. */

export const AUDIENCE_CHOICES: readonly {
	value: LessonAudience;
	label: string;
	description: string;
}[] = [
	{
		value: 'operator',
		label: 'Only sessions you run yourself',
		description: 'Not the ones a program starts.'
	},
	{ value: 'any', label: 'Every session', description: 'The ones a program starts included.' }
];

function withRole(role: string | null): string {
	return role === null
		? 'only sessions with one stage role'
		: `only sessions with the role ${role}`;
}

/** Who gets the lesson now. */
export function whoGetsIt(filing: LessonFiledAs): string {
	return filing.audience === 'stage_role' ? withRole(filing.role) : audienceWord(filing.audience);
}

/** A change to a stage role holds the role itself, in place of a code. */
function audienceWord(value: string | null): string {
	if (value === null) return 'not decided';
	if (value === 'any') return 'every session';
	if (value === 'operator') return 'only sessions you run yourself';
	return withRole(value === 'stage_role' ? null : value);
}

const FIELD_NAMES = { topic: 'Topic', audience: 'Who gets it', placement: 'Placement' } as const;

type FilingField = keyof typeof FIELD_NAMES;
export type FilingChange = LessonChange & { field: FilingField };

/** The changes that are about filing, newest first. */
export function filingChanges(changes: readonly LessonChange[]): FilingChange[] {
	return changes
		.filter((change): change is FilingChange => change.field in FIELD_NAMES)
		.sort((a, b) => b.id - a.id);
}

export interface ChangeWords {
	name: string;
	now: string;
	/** Null when it had no value before. */
	was: string | null;
}

export function changeWords(change: FilingChange): ChangeWords {
	const name = FIELD_NAMES[change.field];
	if (change.field === 'audience') {
		return { name, now: audienceWord(change.new_value), was: audienceWord(change.old_value) };
	}
	return { name, now: change.new_value ?? 'removed', was: change.old_value };
}

export interface CauseWords {
	text: string;
	/** The view of the topic pairs, on the memory page, where the cause can be seen. */
	view: 'merged' | 'apart' | null;
}

const CAUSES = new Map<string, CauseWords>([
	['operator', { text: 'filed by hand', view: null }],
	['topic_assign', { text: 'mike chose the topic', view: null }],
	['topic_named', { text: 'mike named the topic', view: null }],
	['lesson_audience', { text: 'mike decided who gets it', view: null }],
	[
		'not_sure_enough_to_widen',
		{ text: 'mike was not sure enough to send it to every session', view: null }
	],
	['topic_merge', { text: 'two topics were merged', view: 'merged' }],
	['topic_merge_undone', { text: 'a merge was undone', view: 'apart' }]
]);

export function causeWords(cause: string | null): CauseWords {
	if (cause === null) return { text: 'not recorded who changed it', view: null };
	return CAUSES.get(cause) ?? { text: cause, view: null };
}

/** What a save says once it is stored; mike may write a topic differently from how it was typed. */
export function savedSentence(sent: LessonFiling, filed: LessonFiled): string {
	return sent.topic === undefined || filed.topic === null || filed.topic === sent.topic
		? 'Saved.'
		: `Saved as ${filed.topic}.`;
}

/**
 * What a save stored whose answer was lost, read from the changes before and after it. Null when
 * they do not show all of what was sent.
 */
export function storedAnyway(
	lessonId: number,
	sent: LessonFiling,
	before: readonly LessonChange[],
	after: readonly LessonChange[]
): LessonFiled | null {
	const last = Math.max(0, ...before.map((change) => change.id));
	const byHand = (field: FilingField) =>
		filingChanges(after).find(
			(change) => change.id > last && change.field === field && change.cause === 'operator'
		)?.new_value ?? null;
	const topic = sent.topic === undefined ? null : byHand('topic');
	if (sent.topic !== undefined && topic === null) return null;
	if (sent.audience !== undefined && byHand('audience') !== sent.audience) return null;
	return { id: lessonId, topic, audience: sent.audience ?? null };
}
