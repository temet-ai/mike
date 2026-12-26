import { describe, expect, it } from 'vitest';
import { MADE_UP_MOVE } from './__fixtures__/calibration';
import { moveLines } from './moves';

const FIGURES = {
	labels: null,
	from_right: null,
	to_right: null,
	difference_low: null,
	difference_high: null
};

describe('moveLines', () => {
	it('says who decides, since when, and on what comparison', () => {
		expect(moveLines([MADE_UP_MOVE])).toEqual([
			{
				key: 'corrected:2026-12-22T08:15:00Z',
				what: 'Whether a turn was corrected: decided by the local model (small-judge-1) since 22 December 2026, before that by Jev.',
				facts: [
					{ label: 'Labelled turns', value: '1,200' },
					{ label: 'Local model matched', value: '82.7%' },
					{ label: 'Jev matched', value: '78.8%' },
					{ label: 'Difference', value: '+3.8 points' },
					{ label: '95% interval', value: '+1.2 to +6.4' }
				],
				source: { text: 'The comparison', href: 'https://example.com/comparison' },
				at: '2026-12-22T08:15:00Z',
				reverses: false
			}
		]);
	});

	it('says of a move back to Jev, without figures, where the reason came from', () => {
		const back = {
			...MADE_UP_MOVE,
			...FIGURES,
			from_answerer: 'made-up/small-judge-1',
			to_answerer: 'jev',
			source: 'It fell behind for two weeks.'
		};
		const [line] = moveLines([back]);
		expect(line?.what).toBe(
			'Whether a turn was corrected: decided by Jev since 22 December 2026, before that by the local model (small-judge-1).'
		);
		expect(line?.facts).toEqual([]);
		expect(line?.source).toEqual({ text: 'It fell behind for two weeks.', href: null });
	});

	it('names Claude where Claude decided before', () => {
		const [line] = moveLines([{ ...MADE_UP_MOVE, from_answerer: 'claude/sonnet' }]);
		expect(line?.what).toContain('before that by Claude sonnet.');
		expect(line?.facts.map((fact) => fact.label)).toContain('Claude sonnet matched');
	});

	it('does not say a model decides once the setting was switched back', () => {
		const [line] = moveLines([{ ...MADE_UP_MOVE, in_force: false }]);
		expect(line?.what).toBe(
			'Whether a turn was corrected: decided by Jev. The local model (small-judge-1) took over from Jev on 22 December 2026 and was switched back in the settings.'
		);
	});

	it('names who decides now when that changed after the move', () => {
		const what = (changed: object) =>
			moveLines([{ ...MADE_UP_MOVE, in_force: false, ...changed }])[0]?.what;
		const back = { from_answerer: 'made-up/small-judge-1', to_answerer: 'jev' };
		expect(what({ decided_by: 'claude/sonnet' })).toBe(
			'Whether a turn was corrected: decided by Claude sonnet. The local model (small-judge-1) took over from Jev on 22 December 2026 and was switched back in the settings.'
		);
		expect(what({ ...back, decided_by: 'claude/sonnet' })).toBe(
			'Whether a turn was corrected: decided by Claude sonnet. Handed back to Jev on 22 December 2026.'
		);
		expect(what({ ...back, decided_by: 'made-up/small-judge-1' })).toBe(
			'Whether a turn was corrected: decided by the local model (small-judge-1). Handed back to Jev on 22 December 2026 and switched on again in the settings.'
		);
		expect(what({ decided_by: 'local/small-judge-1' })).toBe(
			'Whether a turn was corrected: decided by the local model (small-judge-1).'
		);
	});

	it('says of a move that a later one replaced only what happened then', () => {
		const back = {
			...MADE_UP_MOVE,
			from_answerer: 'made-up/small-judge-1',
			to_answerer: 'jev',
			moved_at: '2026-12-24T08:15:00Z',
			reverses: true
		};
		const lines = moveLines([{ ...MADE_UP_MOVE, in_force: false, decided_by: 'jev' }, back]);
		expect(lines.map((line) => [line.reverses, line.what])).toEqual([
			[
				true,
				'Whether a turn was corrected: decided by Jev since 24 December 2026, before that by the local model (small-judge-1).'
			],
			[
				false,
				'Whether a turn was corrected: the local model (small-judge-1) took over from Jev on 22 December 2026.'
			]
		]);
	});
});
