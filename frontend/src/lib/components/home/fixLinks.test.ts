import { describe, expect, it } from 'vitest';
import { fixSegments, shortFix } from './fixLinks';

describe('fixSegments', () => {
	it('turns an external URL into a link and keeps the sentence full stop as text', () => {
		expect(
			fixSegments('Add credit at https://openrouter.ai/settings/credits. Workers resume.')
		).toEqual([
			{ kind: 'text', text: 'Add credit at ' },
			{
				kind: 'link',
				text: 'https://openrouter.ai/settings/credits',
				href: 'https://openrouter.ai/settings/credits',
				external: true
			},
			{ kind: 'text', text: '. Workers resume.' }
		]);
	});

	it('turns an in-app path into an internal link', () => {
		expect(fixSegments('Enable embedding.enabled at /settings/embedding')).toEqual([
			{ kind: 'text', text: 'Enable embedding.enabled at ' },
			{ kind: 'link', text: '/settings/embedding', href: '/settings/embedding', external: false }
		]);
	});

	it('leaves text without links alone', () => {
		expect(fixSegments('Check that Postgres is reachable')).toEqual([
			{ kind: 'text', text: 'Check that Postgres is reachable' }
		]);
	});

	it('does not treat a slash inside a word as a path', () => {
		expect(fixSegments('read/write access')).toEqual([{ kind: 'text', text: 'read/write access' }]);
	});
});

describe('fixSegments and disk paths', () => {
	it('leaves a path on the disk as text', () => {
		expect(fixSegments('Run it in /mnt/data/projects/temet and see /settings/workers')).toEqual([
			{ kind: 'text', text: 'Run it in /mnt/data/projects/temet and see ' },
			{ kind: 'link', text: '/settings/workers', href: '/settings/workers', external: false }
		]);
	});
});

describe('shortFix', () => {
	it('keeps the first sentence and drops a trailing by-hand clause', () => {
		expect(shortFix('Open the log by hand. Then read it.')).toBe('Open the log');
	});

	it('names a folder on the disk by its last part', () => {
		expect(shortFix('Run it in /srv/projects/example-app')).toBe('Run it in example-app');
	});

	it('answers at once for a long run of slashes', () => {
		const text = `Run it in /${'!/'.repeat(5000)}`;
		const started = performance.now();
		expect(shortFix(text)).toBe(text);
		const blanks = `Run${' '.repeat(100_000)}it`;
		expect(shortFix(blanks)).toBe(blanks);
		expect(fixSegments(`http://${'.'.repeat(100_000)}x`)).toHaveLength(1);
		expect(performance.now() - started).toBeLessThan(500);
	});
});
