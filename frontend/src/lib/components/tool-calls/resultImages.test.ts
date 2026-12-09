import { describe, expect, it } from 'vitest';
import { formatImageBytes, splitResultImages } from './resultImages';

const png = { type: 'image', source: { type: 'base64', data: 'iVBORw0KGgoAAAA=' } };

describe('splitResultImages', () => {
	it('pulls base64 image blocks out and sniffs the type', () => {
		const { images, rest } = splitResultImages([png]);
		expect(images).toHaveLength(1);
		expect(images[0]?.type).toBe('PNG');
		expect(images[0]?.src.startsWith('data:image/png;base64,')).toBe(true);
		expect(images[0]?.bytes).toBe(11);
		expect(rest).toBeNull();
	});
	it('keeps the other blocks and uses a declared media type', () => {
		const text = { type: 'text', text: 'hello' };
		const jpeg = {
			type: 'image',
			source: { type: 'base64', media_type: 'image/jpeg', data: 'AAAA' }
		};
		const { images, rest } = splitResultImages([text, jpeg]);
		expect(images[0]?.type).toBe('JPEG');
		expect(rest).toEqual([text]);
	});
	it('leaves a text result alone', () => {
		expect(splitResultImages('plain')).toEqual({ images: [], rest: 'plain' });
	});
});

describe('formatImageBytes', () => {
	it('uses KB and MB', () => {
		expect(formatImageBytes(204800)).toBe('200 KB');
		expect(formatImageBytes(3 * 1024 * 1024)).toBe('3.0 MB');
	});
});
