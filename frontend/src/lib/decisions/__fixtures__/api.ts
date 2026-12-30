import type { Review } from '$lib/api/decisions';
import { splitCalibrationFixture } from './calibration';
import { heldFixture } from './held';
import { modelRunsFixture } from './modelRuns';
import { detailFixture, pointsFixture, retiredFixture } from './points';
import {
	learnedFixture,
	recordFixture,
	recordsFixture,
	severalQuestionsFixture,
	unansweredFixture
} from './records';
import { windowOf } from '../format';

export interface Answer {
	status?: number;
	body: unknown;
}

const refusal = (status: number, error: string, more: object = {}): Answer => ({
	status,
	body: { error, ...more }
});

function pointAnswer(name: string, search: URLSearchParams): Answer {
	if (retiredFixture().points.some((p) => p.name === name))
		return refusal(404, `${name} is retired`, { retired: true });
	try {
		return { body: detailFixture(name, windowOf(search.get('days'))) };
	} catch {
		return refusal(404, `no decision point is called ${name}`);
	}
}

/** What the decisions API answers to one GET, from the fixtures. Null for a path it does not have. */
export function decisionsAnswer(path: string, reviews: Review[] = []): Answer | null {
	const { pathname, searchParams } = new URL(path, 'http://localhost');
	if (pathname === '/api/supplied-items/figures')
		return { body: { receipts: { held_lessons_compared: { comparisons: heldFixture() } } } };
	const [, api, area, kind, name, rest] = pathname.split('/');
	if (api !== 'api' || area !== 'decisions') return null;
	if (kind === 'calibration') return { body: splitCalibrationFixture() };
	if (kind === 'model-runs') return { body: { runs: modelRunsFixture() } };
	if (kind === 'retired') return { body: retiredFixture() };
	if (kind === 'points' && name === undefined)
		return { body: pointsFixture(windowOf(searchParams.get('days'))) };
	if (kind === 'points' && name !== undefined) {
		if (rest !== 'records') return pointAnswer(name, searchParams);
		const { records } = recordsFixture();
		if (searchParams.has('before')) return { body: { records: [], next_before: null } };
		return { body: { records, next_before: 9005 } };
	}
	if (kind === 'records') {
		const record = [
			recordFixture(),
			learnedFixture(),
			severalQuestionsFixture(),
			unansweredFixture()
		].find((r) => String(r.id) === name);
		return record === undefined
			? refusal(404, `no decision ${name}`)
			: { body: { ...record, reviews: [...record.reviews, ...reviews] } };
	}
	return null;
}
