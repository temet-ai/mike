import { describe, expect, it } from 'vitest';
import { rejectReasons } from './rejectReasons';

describe('rejectReasons', () => {
	it('offers the five reasons in a fixed order and leaves the written one to the note', () => {
		expect(rejectReasons(false).map((r) => r.value)).toEqual([
			'not_a_correction',
			'too_specific',
			'wrong',
			'only_a_status',
			'duplicate'
		]);
	});

	it('words only the first reason differently for what a session left out', () => {
		const [first, ...rest] = rejectReasons(false);
		const [firstOfFind, ...restOfFind] = rejectReasons(true);
		expect(first?.text).toBe("This wasn't something I was correcting");
		expect(firstOfFind?.text).toBe('Nothing was left out here');
		expect(restOfFind).toEqual(rest);
	});
});
