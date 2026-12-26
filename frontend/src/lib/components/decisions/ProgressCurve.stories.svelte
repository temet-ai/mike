<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, within } from 'storybook/test';
	import type { Fit } from '$lib/api/decisions';
	import { without } from '$lib/decisions/__fixtures__/points';
	import { fitOf, PROGRESS_POINTS } from '$lib/decisions/__fixtures__/progress';
	import ProgressCurve from './ProgressCurve.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/ProgressCurve',
		component: ProgressCurve,
		tags: ['autodocs']
	});

	const judge = PROGRESS_POINTS.turn_judge().fits;
	const newest = (fits: Fit[], axis: string) => {
		const found = fits.find((fit) => fit.axis === axis && (fit.curve ?? []).length > 0);
		if (!found) throw new Error(`No curve of ${axis} in the fixture`);
		return found;
	};
	const empty = fitOf({ variant: 'judge_v1', axis: 'empty' }, '2026-12-20T08:00:00Z');
	const CURVES: { name: string; fit: Fit; labelled?: boolean }[] = [
		{ name: 'chosen', fit: newest(judge, 'check_happened') },
		{ name: 'mixed', fit: judge.find((f) => f.axis === 'reaction' && f.decision === 'kept')! },
		{ name: 'hard', fit: newest(judge, 'backed_by_a_check') },
		{ name: 'few', fit: newest(judge, 'corrected') },
		{ name: 'preview', fit: newest(judge, 'finds_fault'), labelled: true },
		{ name: 'nothing_learned', fit: newest(PROGRESS_POINTS.lesson_supply().fits, 'applicable') },
		{ name: 'no_step', fit: newest(PROGRESS_POINTS.thread_pick().fits, 'late') },
		{ name: 'none', fit: empty },
		{ name: 'older', fit: without(empty, 'curve') }
	];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const of = (name: string) => {
			const found = canvasElement.querySelector<HTMLElement>(`[data-curve="${name}"]`);
			if (!found) throw new Error(`No curve named ${name}`);
			return found;
		};
		const words = (name: string) => of(name).textContent?.replace(/\s+/g, ' ').trim() ?? '';
		const part = (name: string, which: string) => [
			...of(name).querySelectorAll<SVGGraphicsElement>(`[data-part="${which}"]`)
		];

		// A preview made no model, so nothing in it has the colour of one or the words for one.
		const probe = canvasElement.querySelector('[data-probe]');
		const model = probe ? getComputedStyle(probe).color : '';
		const colours = (name: string) =>
			[...of(name).querySelectorAll('*')].flatMap((element) => {
				const { color, fill, stroke, backgroundColor, backgroundImage, borderColor } =
					getComputedStyle(element);
				return [color, fill, stroke, backgroundColor, backgroundImage, borderColor];
			});
		const hasModel = (name: string) => colours(name).some((colour) => colour.includes(model));
		await expect(model).toMatch(/^(rgb|oklch|color)/);
		await expect(hasModel('chosen')).toBe(true);
		for (const name of ['preview', 'nothing_learned']) {
			await expect(hasModel(name)).toBe(false);
			await expect(words(name)).not.toMatch(/chosen|learning curve|better|improved|\bup\b/i);
			await expect(part(name, 'wash')).toHaveLength(0);
		}
		await expect(words('preview')).toContain('Preview, no model made');

		// Both points stand on the edge of the grey area, and the last step has a tick lower down.
		await expect(words('nothing_learned')).toContain(
			'16 of 24 right. Always giving the same answer gets 16 of 24, so nothing is learned yet.'
		);
		const [area] = part('nothing_learned', 'same');
		const middles = [
			...of('nothing_learned').querySelectorAll<SVGGElement>(
				'.curve__plot [data-slot="progress-marker"]'
			)
		].map((marker) => Number(/,([\d.]+)\)/.exec(marker.getAttribute('transform') ?? '')?.[1]));
		await expect(middles).toHaveLength(2);
		for (const middle of middles)
			await expect(middle).toBeCloseTo(Number(area?.getAttribute('y')), 3);
		await expect(part('nothing_learned', 'own')).toHaveLength(1);
		await expect(part('nothing_learned', 'missing')).toHaveLength(1);
		await expect(words('nothing_learned')).toContain('too few');
		await expect(words('nothing_learned')).toContain(
			'25%: nothing can be learned from so few cases'
		);

		// Only enough cases that all stand for the point give a percentage.
		await expect(part('chosen', 'share').map((text) => text.textContent?.trim())).toEqual(['88%']);
		for (const name of ['mixed', 'hard', 'few', 'preview', 'nothing_learned'])
			await expect(part(name, 'share')).toHaveLength(0);
		await expect(part('hard', 'same')).toHaveLength(0);
		await expect(words('hard')).toMatch(/15 of 21 hard or partial cases right\.$/);

		await expect(words('no_step')).toBe('Nothing can be learned from so few cases.');
		await expect(words('none')).toBe('No curve was recorded for this fit.');
		await expect(words('older')).toBe('—');

		const [, row] = within(of('chosen')).getAllByRole('row');
		await userEvent.hover(row!);
		await expect(row).toHaveAttribute('data-marked');
	}}
>
	{#snippet template()}
		<span class="text-[var(--data-teal-fg)]" data-probe></span>
		<div class="flex w-[570px] flex-col gap-6 bg-[var(--surface-card)] p-4">
			{#each CURVES as { name, fit, labelled } (name)}
				<div data-curve={name}><ProgressCurve {fit} {name} {labelled} /></div>
			{/each}
		</div>
	{/snippet}
</Story>
