import { getLessonDetail, type LessonDetail } from '$lib/api/improvement';
import { sendOrFindOut } from '$lib/decisions/sendOrFindOut';

export type LessonAnswer = 'approved' | 'rejected';

export interface DecidedLesson {
	as: LessonAnswer;
	/** The lesson as mike has it now, read only when the reply to the answer got lost. */
	read: LessonDetail | null;
}

/** Sends the answer to a waiting lesson and says how it is decided now, which another answer may have done. */
export function decideLesson(
	id: number,
	as: LessonAnswer,
	send: () => Promise<unknown>
): Promise<DecidedLesson> {
	return sendOrFindOut<DecidedLesson>(
		async () => {
			await send();
			return { as, read: null };
		},
		async () => {
			const read = await getLessonDetail(id);
			if (read.stage === 'raw') return null;
			return { as: read.stage === 'archived' ? 'rejected' : 'approved', read };
		}
	);
}
