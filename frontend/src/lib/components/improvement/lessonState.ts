import type { LessonDetail } from '$lib/api/improvement';
import { formatDayClock } from '$lib/components/eval/evalReview';

export type LessonState = 'waiting' | 'approved' | 'retired' | 'rejected' | 'archived';

type Decided = Pick<
	LessonDetail,
	| 'id'
	| 'stage'
	| 'source'
	| 'wentLiveAt'
	| 'approvedBy'
	| 'archivedAt'
	| 'archivedReason'
	| 'retirement'
>;

type Supplied = Pick<
	LessonDetail,
	| 'sessionCount'
	| 'wentLiveAt'
	| 'outcomes'
	| 'effect'
	| 'measuredFrom'
	| 'measuredDays'
	| 'retirement'
>;

export const STATE_TITLE: Record<LessonState, string> = {
	waiting: 'Lesson waiting on you',
	approved: 'Approved lesson',
	retired: 'Approved lesson, no longer sent',
	rejected: 'Rejected lesson',
	archived: 'Archived lesson'
};

const ARCHIVED_BECAUSE: Record<string, string> = {
	duplicate: 'another lesson says the same',
	expired: 'its time ran out',
	trimmed: 'its project had more lessons than it may hold',
	superseded: 'a newer lesson replaced it',
	operator: 'it was deleted',
	not_a_lesson: 'it was no rule that a session can follow'
};

export function lessonState(lesson: Decided): LessonState {
	if (lesson.stage === 'raw') return 'waiting';
	if (lesson.stage === 'archived') {
		return lesson.archivedReason === 'rejected_by_operator' ? 'rejected' : 'archived';
	}
	return lesson.retirement === null ? 'approved' : 'retired';
}

function on(iso: string | null): string {
	const when = formatDayClock(iso);
	return when === null ? '' : ` on ${when}`;
}

function approval(lesson: Decided): string {
	const when = on(lesson.wentLiveAt);
	if (lesson.approvedBy === 'operator') return `You approved it${when}`;
	if (lesson.approvedBy === 'judge') return `The judge approved it by itself${when}`;
	if (lesson.source === 'directive') return 'It comes from a directive you approved';
	return `It was approved${when}`;
}

/** What the lesson's state is, and what can still be done in it. */
export function stateLine(lesson: Decided): string {
	switch (lessonState(lesson)) {
		case 'waiting':
			return 'Read where it came from, then approve it (edit the wording first if you want) or reject it.';
		case 'approved':
			return `${approval(lesson)}, and sessions get it. To withdraw it, ask a session to delete lesson ${lesson.id}.`;
		case 'retired': {
			const since = formatDayClock(lesson.retirement?.retiredAt);
			return lesson.retirement?.kind === 'superseded'
				? `${approval(lesson)}. A newer lesson replaced it on ${since}, so no session gets it; search still finds it.`
				: `${approval(lesson)}. Its judged uses spoke against it, so no session has got it since ${since}; search still finds it.`;
		}
		case 'rejected':
			return `You rejected it${on(lesson.archivedAt)}, so no session gets it.`;
		case 'archived': {
			const because = ARCHIVED_BECAUSE[lesson.archivedReason ?? ''];
			return `It was archived${on(lesson.archivedAt)}${because ? ` because ${because}` : ''}, so no session gets it.`;
		}
	}
}

function counted(n: number, one: string): string {
	return `${n} ${one}${n === 1 ? '' : 's'}`;
}

function windowIsOver(lesson: Supplied, now: Date): boolean {
	if (lesson.wentLiveAt === null) return false;
	return now.getTime() - Date.parse(lesson.wentLiveAt) > lesson.measuredDays * 86_400_000;
}

/** How far the lesson has come since it went live, and from how many on its effect is shown. */
export function supplyLine(lesson: Supplied, now: Date = new Date()): string {
	const since = formatDayClock(lesson.wentLiveAt, now);
	const sent = `Sent to ${counted(lesson.sessionCount, 'session')}${since ? ` since ${since}` : ''}, with ${counted(lesson.outcomes.judged, 'judged use')}.`;
	const { effect, measuredFrom, measuredDays, retirement } = lesson;
	if (effect?.status === 'measured' || retirement !== null) return sent;
	if (effect?.status === 'not_enough_data' && windowIsOver(lesson, now)) {
		return `${sent} Too few turns were judged to show its effect on the project: ${effect.nBefore} from the ${measuredDays} days before and ${effect.nAfter} from the ${measuredDays} days after, and it takes ${measuredFrom} of each.`;
	}
	const soFar =
		effect?.status === 'not_enough_data'
			? `so far ${effect.nBefore} and ${effect.nAfter}`
			: 'none counted yet';
	return `${sent} Its effect on the project shows once ${measuredFrom} turns from the ${measuredDays} days before and ${measuredFrom} from the ${measuredDays} days after are judged; ${soFar}.`;
}
