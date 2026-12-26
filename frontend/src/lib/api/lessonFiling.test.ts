import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	decideTopicMerge,
	fileLesson,
	getLessonChanges,
	getTopicMergeLessons,
	getTopicMerges
} from './lessonFiling';

const { sendJson, invalidateApiCache } = vi.hoisted(() => ({
	sendJson: vi.fn(),
	invalidateApiCache: vi.fn()
}));
vi.mock('./sendJson', () => ({ sendJson }));
vi.mock('$lib/stores/cache/apiCache.svelte', () => ({ invalidateApiCache }));

beforeEach(() => {
	sendJson.mockResolvedValue({});
});
afterEach(() => vi.clearAllMocks());

describe('lesson filing', () => {
	it('reads topic pairs of one status, or all of them', async () => {
		await getTopicMerges('suggested');
		await getTopicMerges();
		expect(sendJson.mock.calls).toEqual([
			['GET', '/api/lessons/topic-merges?status=suggested'],
			['GET', '/api/lessons/topic-merges']
		]);
	});

	it('sends a decision on two topics and drops the lessons it has kept', async () => {
		await decideTopicMerge(12, false);
		expect(sendJson).toHaveBeenCalledWith('POST', '/api/lessons/topic-merges/12/decision', {
			together: false
		});
		expect(invalidateApiCache).toHaveBeenCalledWith('/api/lessons');
	});

	it('files a lesson with only what was changed', async () => {
		await fileLesson(4, { audience: 'any' });
		expect(sendJson).toHaveBeenCalledWith('POST', '/api/lessons/4/filing', { audience: 'any' });
		expect(invalidateApiCache).toHaveBeenCalledWith('/api/lessons');
	});

	it('keeps what it has when mike refuses', async () => {
		sendJson.mockRejectedValue(new Error('no active lesson with that id'));
		await expect(fileLesson(4, { topic: 'releases' })).rejects.toThrow('no active lesson');
		expect(invalidateApiCache).not.toHaveBeenCalled();
	});

	it('reads what changed about a lesson, and the lessons of two topics', async () => {
		await getLessonChanges(4);
		await getTopicMergeLessons(12);
		expect(sendJson.mock.calls).toEqual([
			['GET', '/api/lessons/4/changes'],
			['GET', '/api/lessons/topic-merges/12/lessons']
		]);
	});
});
