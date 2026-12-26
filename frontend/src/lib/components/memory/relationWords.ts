import type { LessonRelation, RelationKind, RightKind } from '$lib/api/memoryFeedback';
import type { ReasonChoice } from '$lib/components/improvement/ReasonChoices.svelte';

interface KindWords {
	kind: RightKind;
	/** Between the two lessons: "Lesson 412 … lesson 398". */
	claim: string;
	/** After "Reject, because lesson 412". */
	choice: string;
}

const KINDS: readonly KindWords[] = [
	{ kind: 'supersedes', claim: 'replaces', choice: 'replaces it' },
	{ kind: 'refines', claim: 'adds to', choice: 'adds to it' },
	{ kind: 'recurs', claim: 'says the same as', choice: 'says the same again' },
	{ kind: 'contradicts', claim: 'says the opposite of', choice: 'says the opposite' },
	{ kind: 'unrelated', claim: 'is unrelated to', choice: 'is unrelated' }
];

type Pair = Pick<LessonRelation, 'from_lesson_id' | 'to_lesson_id' | 'kind'>;

function claimWords(kind: RightKind): string {
	return KINDS.find((k) => k.kind === kind)?.claim ?? kind;
}

/** What mike says the two lessons are to each other. */
export function relationClaim(pair: Pair): string {
	return `Lesson ${pair.from_lesson_id} ${claimWords(pair.kind)} lesson ${pair.to_lesson_id}`;
}

export function rejectLabel(pair: Pair): string {
	return `Reject, because lesson ${pair.from_lesson_id}`;
}

/** What the lessons can be to each other instead of `kind`. */
export function otherKinds(kind: RelationKind): ReasonChoice<RightKind>[] {
	return KINDS.filter((k) => k.kind !== kind).map((k) => ({ value: k.kind, text: k.choice }));
}

export function confirmedResult(pair: Pair): string {
	return pair.kind === 'supersedes'
		? `Confirmed. Sessions no longer get lesson ${pair.to_lesson_id}.`
		: 'Confirmed. Nothing else changes.';
}

export function rejectedResult(pair: Pair, rightKind?: RightKind): string {
	if (rightKind === undefined) return 'Rejected.';
	const { from_lesson_id: from, to_lesson_id: to } = pair;
	return `Rejected, because lesson ${from} ${claimWords(rightKind)} lesson ${to}. No new relation is made.`;
}

/** What an answer says that came too late: the relation had been decided the other way. */
export function decidedBefore(relation: Pair & Pick<LessonRelation, 'status'>): string {
	if (relation.status !== 'confirmed') return 'It had already been rejected.';
	return relation.kind === 'supersedes'
		? `It had already been confirmed. Sessions no longer get lesson ${relation.to_lesson_id}.`
		: 'It had already been confirmed.';
}
