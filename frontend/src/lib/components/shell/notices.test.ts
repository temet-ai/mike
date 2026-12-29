import { describe, expect, it } from 'vitest';
import type { Fact } from '$lib/api/state';
import { noticeKey, noticeLists, noticeWords } from './notices';

function fact(id: string, detail: string, overrides: Partial<Fact> = {}): Fact {
	return {
		id,
		label: id,
		state: 'degraded',
		affects_sessions: false,
		known: true,
		detail,
		fix: '',
		observed_at: '2026-12-10T09:55:00Z',
		...overrides
	};
}

describe('noticeLists', () => {
	it('leaves out what is not known', () => {
		const lists = noticeLists({
			alerts: [fact('persistence', 'not probed', { known: false }), fact('llm_credit', 'out')],
			notices: [fact('repeated_failures', 'not known', { known: false })]
		});
		expect(lists.alerts.map((f) => f.id)).toEqual(['llm_credit']);
		expect(lists.notices).toEqual([]);
	});

	it('keeps two facts with one id and different words, and shows the same fact once', () => {
		const { notices } = noticeLists({
			alerts: [],
			notices: [fact('link', 'a is down'), fact('link', 'b is down'), fact('link', 'a is down')]
		});
		expect(notices.map(noticeKey)).toEqual(['link:a is down', 'link:b is down']);
	});
});

describe('noticeWords', () => {
	it('says a title once, and keeps a sentence that needs its subject', () => {
		const words = (id: string, label: string, detail: string) =>
			noticeWords(fact(id, detail, { label }));
		expect(words('link', 'LLM link', 'LLM link provider:agy is logged out')).toBe(
			'provider:agy is logged out'
		);
		expect(words('worker_role', 'Worker role', 'Worker role steerer is lease expired')).toBe(
			'steerer is lease expired'
		);
		expect(words('side_calls', 'Side calls', 'Side calls run on x')).toBe('Side calls run on x');
	});
});
