import { describe, expect, it } from 'vitest';
import { FAILING } from '$lib/test-support/stateFixtures';
import { failureLines, failureRows, repaintRows } from './failing';

const named = (name: string) => {
	const hit = FAILING.find((failure) => failure.name === name);
	if (!hit) throw new Error(`no fixture ${name}`);
	return hit;
};

describe('failureLines', () => {
	it('puts reasons with the same count and start on one line', () => {
		const [line, ...rest] = failureLines(named('usage_audit'));
		expect(rest).toEqual([]);
		expect(line?.times).toBe(3);
		expect(line?.texts).toHaveLength(4);
	});

	it('gives reasons with other counts their own line', () => {
		const lines = failureLines(named('memory_keeper'));
		expect(lines.map((l) => [l.pass, l.times])).toEqual([
			['Scheduled passes', 212],
			['Scheduled passes', 9],
			['Event passes', 57]
		]);
	});

	it('adds the latest failure when it gave another reason', () => {
		const lines = failureLines(named('lesson_relations'));
		expect(lines.map((l) => l.times)).toEqual([6, null]);
		expect(lines[1]?.last_at).toBe(named('lesson_relations').passes[0]?.last_at);
	});
});

describe('repaintRows', () => {
	const usage = named('usage_audit');
	const others = FAILING.filter((f) => f.name !== 'usage_audit');

	it('keeps every row in its place and leaves a new failure waiting', () => {
		const shown = failureRows(FAILING.filter((f) => f.name !== 'learning_promote'));
		const { rows, waiting } = repaintRows(shown, others);
		expect(rows.map((r) => r.failure.anchor)).toEqual(shown.map((r) => r.failure.anchor));
		expect(rows.filter((r) => !r.failing).map((r) => r.failure.name)).toEqual(['usage_audit']);
		expect(waiting).toBe(1);
	});

	it('repaints counts, and leaves a row alone when it has another line now', () => {
		const pass = usage.passes[0]!;
		const again = {
			...usage,
			passes: [{ ...pass, reasons: pass.reasons.map((r) => ({ ...r, times: 4 })) }]
		};
		const counted = repaintRows(failureRows([usage]), [again]);
		expect(counted.waiting).toBe(0);
		expect(failureLines(counted.rows[0]!.failure)[0]?.times).toBe(4);

		const other = {
			...again,
			passes: [{ ...again.passes[0]!, differing_latest: [{ text: 'the disk is full' }] }]
		};
		const held = repaintRows(failureRows([usage]), [other]);
		expect(held.waiting).toBe(1);
		expect(held.rows[0]?.failure).toBe(usage);
	});
});
