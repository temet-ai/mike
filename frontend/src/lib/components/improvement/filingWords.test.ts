import { describe, expect, it } from 'vitest';
import type { LessonChange } from '$lib/api/lessonFiling';
import {
	causeWords,
	changeWords,
	filingChanges,
	savedSentence,
	storedAnyway,
	whoGetsIt
} from './filingWords';

function change(over: Partial<LessonChange> = {}): LessonChange {
	return {
		id: 1,
		field: 'topic',
		old_value: null,
		new_value: 'glaze-tests',
		lesson_revision: 1,
		cause: 'operator',
		attempt_id: null,
		changed_at: '2026-12-20T10:00:00Z',
		...over
	};
}

function wordsOf(over: Partial<LessonChange>) {
	return changeWords(filingChanges([change(over)])[0]!);
}

describe('the changes', () => {
	it('are those about filing, newest first', () => {
		const fields = ['topic', 'text', 'audience', 'archived', 'placement'] as const;
		const listed = filingChanges(fields.map((field, id) => change({ id, field })));
		expect(listed.map((c) => c.field)).toEqual(['placement', 'audience', 'topic']);
	});

	it('say what a topic is, and what it was if it had one', () => {
		expect(wordsOf({})).toEqual({ name: 'Topic', now: 'glaze-tests', was: null });
		expect(wordsOf({ old_value: 'glazes' }).was).toBe('glazes');
		expect(wordsOf({ old_value: 'glazes', new_value: null })).toEqual({
			name: 'Topic',
			now: 'removed',
			was: 'glazes'
		});
	});

	it('say who got the lesson before, also when that was not decided', () => {
		expect(wordsOf({ field: 'audience', old_value: null, new_value: 'any' })).toEqual({
			name: 'Who gets it',
			now: 'every session',
			was: 'not decided'
		});
		expect(wordsOf({ field: 'audience', old_value: 'operator', new_value: 'reviewer' })).toEqual({
			name: 'Who gets it',
			now: 'only sessions with the role reviewer',
			was: 'only sessions you run yourself'
		});
	});

	it('say who or what made them, and keep a code that has no words', () => {
		expect(causeWords('operator')).toEqual({ text: 'filed by hand', view: null });
		expect(causeWords('topic_merge').view).toBe('merged');
		expect(causeWords('topic_merge_undone').view).toBe('apart');
		expect(causeWords(null).text).toBe('not recorded who changed it');
		expect(causeWords('the author said who it is for').text).toBe('the author said who it is for');
	});
});

describe('whoGetsIt', () => {
	it.each([
		['any', null, 'every session'],
		['operator', null, 'only sessions you run yourself'],
		['stage_role', 'reviewer', 'only sessions with the role reviewer'],
		['stage_role', null, 'only sessions with one stage role'],
		[null, null, 'not decided']
	] as const)('puts %s with role %s as "%s"', (audience, role, words) => {
		expect(whoGetsIt({ topic: null, audience, role })).toBe(words);
	});
});

describe('savedSentence', () => {
	it('names the topic only when mike wrote it differently', () => {
		const filed = { id: 7, topic: 'glaze-tests', audience: null };
		expect(savedSentence({ topic: 'glaze-tests' }, filed)).toBe('Saved.');
		expect(savedSentence({ topic: 'Glaze Tests' }, filed)).toBe('Saved as glaze-tests.');
		expect(savedSentence({ audience: 'any' }, { id: 7, topic: null, audience: 'any' })).toBe(
			'Saved.'
		);
	});
});

describe('storedAnyway', () => {
	const before = [change({ id: 4, new_value: 'glazes' })];
	const topic = change({ id: 5, old_value: 'glazes' });
	const audience = change({ id: 6, field: 'audience', new_value: 'any' });

	it('finds a save whose answer was lost', () => {
		const sent = { topic: 'Glaze Tests', audience: 'any' } as const;
		expect(storedAnyway(7, sent, before, [...before, topic, audience])).toEqual({
			id: 7,
			topic: 'glaze-tests',
			audience: 'any'
		});
	});

	it('does not take an older change, one of mike, or half of the save for it', () => {
		expect(storedAnyway(7, { topic: 'glazes' }, before, before)).toBeNull();
		const byMike = { ...topic, cause: 'topic_assign' };
		expect(storedAnyway(7, { topic: 'x' }, before, [...before, byMike])).toBeNull();
		expect(storedAnyway(7, { topic: 'x', audience: 'any' }, before, [topic])).toBeNull();
	});
});
