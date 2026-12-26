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
				what: 'Whether a turn was corrected: decided by small-judge-1 since 22 December 2026, before that by Jev. If it gives no answer in time, Jev decides.',
				figures:
					'Right on 1,200 labelled turns: small-judge-1 82.7%, Jev 78.8%. Difference +3.8 points (95% interval +1.2 to +6.4).',
				source: { text: 'The comparison', href: 'https://example.com/comparison' }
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
			'Whether a turn was corrected: decided by Jev since 22 December 2026, before that by small-judge-1.'
		);
		expect(line?.figures).toBeNull();
		expect(line?.source).toEqual({ text: 'It fell behind for two weeks.', href: null });
	});

	it('does not say a model decides once the setting was switched back', () => {
		const [line] = moveLines([{ ...MADE_UP_MOVE, in_force: false }]);
		expect(line?.what).toBe(
			'Whether a turn was corrected: handed from Jev to small-judge-1 on 22 December 2026, and since then switched back in the settings.'
		);
	});
});
