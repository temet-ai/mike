// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '$lib/api';
import { NoAnswerError } from '$lib/api/decisions';
import type { LessonDetail } from '$lib/api/improvement';
import { LESSON_DETAIL_RAW } from '$lib/test-support/improvementFixtures';

const api = vi.hoisted(() => ({ rejectLessonCandidate: vi.fn(), getLessonDetail: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));
vi.mock('$lib/api/improvement', async (original) => ({
	...(await original<typeof import('$lib/api/improvement')>()),
	...api
}));

import Page from './+page.svelte';

const ID = LESSON_DETAIL_RAW.id;
const lost = new NoAnswerError('POST', `/api/improvement/lessons/${ID}/reject`);

const reasons = () => screen.queryByRole('group', { name: 'Why reject it?' });
const answerLine = () => screen.getByRole('region', { name: 'Decide' });

/** Opens the reasons and picks one; `now` is what the lesson says when it is read again. */
async function rejectAsWrong(failure: Error, now: Partial<LessonDetail>): Promise<void> {
	api.rejectLessonCandidate.mockReset().mockRejectedValue(failure);
	api.getLessonDetail.mockReset().mockResolvedValue({ ...LESSON_DETAIL_RAW, ...now });
	render(Page, { data: { id: ID, lesson: LESSON_DETAIL_RAW, error: null } });
	await fireEvent.click(screen.getByRole('button', { name: 'Reject' }));
	await fireEvent.click(await screen.findByRole('button', { name: 'Just wrong' }));
}

beforeEach(() => {
	Element.prototype.scrollIntoView = vi.fn();
	vi.stubGlobal(
		'fetch',
		vi.fn(async () => Response.json([]))
	);
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
			disconnect() {}
		}
	);
});

afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
});

describe('rejecting a waiting lesson', () => {
	it('shows a rejection that was stored although the reply got lost, with its reason', async () => {
		await rejectAsWrong(lost, {
			stage: 'archived',
			archivedAt: '2026-12-17T08:00:00Z',
			archivedReason: 'rejected_by_operator'
		});

		const said = await within(answerLine()).findByText('Rejected');
		await waitFor(() => expect(document.activeElement).toBe(said));
		expect(screen.getByRole('heading', { level: 1, name: 'Rejected lesson' })).toBeTruthy();
		expect(screen.getByText('Lesson rejected.')).toBeTruthy();
		expect(screen.queryByRole('alert')).toBeNull();
		const picked = within(reasons()!).getByRole('button', { name: /^Just wrong\s?, chosen$/ });
		expect(picked.getAttribute('aria-disabled')).toBe('true');
	});

	it('shows an approval that came before, and no reason with it', async () => {
		await rejectAsWrong(lost, {
			stage: 'daily',
			text: 'Leave the code cleaner than it was.',
			approvedBy: 'operator',
			wentLiveAt: '2026-12-17T08:00:00Z'
		});

		await within(answerLine()).findByText('Approved');
		expect(screen.getByRole('heading', { level: 1, name: 'Approved lesson' })).toBeTruthy();
		expect(screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'The rule' }).value).toBe(
			'Leave the code cleaner than it was.'
		);
		expect(screen.queryByRole('button', { name: /chosen/ })).toBeNull();
	});

	it('keeps the sentence with the reasons while the lesson still waits', async () => {
		await rejectAsWrong(lost, {});

		expect((await within(reasons()!).findByRole('alert')).textContent).toBe(lost.message);
		expect(screen.getAllByRole('alert')).toHaveLength(1);
		await fireEvent.keyDown(within(reasons()!).getByRole('button', { name: /^Just wrong/ }), {
			key: 'Escape'
		});
		expect(reasons()).toBeNull();
		expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Reject' }));
		expect(within(answerLine()).getByRole('alert').textContent).toBe(lost.message);
	});

	it('does not look when mike refused', async () => {
		await rejectAsWrong(new ApiError('lesson 71 was already decided', 409, '/'), {});

		await within(reasons()!).findByText('lesson 71 was already decided');
		expect(api.getLessonDetail).not.toHaveBeenCalled();
	});
});
