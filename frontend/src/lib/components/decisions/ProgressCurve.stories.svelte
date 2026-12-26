<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, within } from 'storybook/test';
	import type { Fit } from '$lib/api/decisions';
	import { without } from '$lib/decisions/__fixtures__/points';
	import { curveOf, fitOf, PROGRESS_POINTS } from '$lib/decisions/__fixtures__/progress';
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
	const selected = [
		...(PROGRESS_POINTS.turn_judge().learned?.selected ?? []),
		...(PROGRESS_POINTS.mail_reply_link().learned?.selected ?? [])
	];
	const empty = fitOf({ variant: 'judge_v1', axis: 'empty' }, '2026-12-20T08:00:00Z');
	const [steep] = PROGRESS_POINTS.mail_reply_link().fits;
	/** A chosen model on 24 cases, whose line rises steeply each time. */
	const rising = (right: number, same: number | null, fixed: number | null): Fit => ({
		...steep!,
		tested_on: { whole: 24, part: 0 },
		curve: curveOf(
			[
				[25, 44, 74, 4, same, 0.71],
				[50, 88, 155, 8, same, 0.52],
				[100, 176, 300, right, same, 0.34]
			],
			24,
			24,
			20,
			fixed
		)
	});
	/** Every way a rising line can fail to show that anything was learned, and its ending. */
	const NOT_SHOWN: { name: string; fit: Fit; ends: RegExp }[] = [
		{
			name: 'below_the_most',
			fit: rising(12, 8, 16),
			ends: /up to 16 of 24, so nothing is learned yet\.$/
		},
		{ name: 'small_lead', fit: rising(17, 8, 16), ends: /16 of 24\. That is too close to tell\.$/ },
		{
			name: 'no_figure',
			fit: rising(22, null, null),
			ends: /There is no figure for always giving the same answer, so this does not show whether anything was learned\.$/
		},
		{
			name: 'perhaps_not_the_most',
			fit: rising(22, 8, null),
			ends: /8 of 24 or more, so this does not show whether anything was learned\.$/
		},
		{
			name: 'under_ten',
			fit: newest(judge, 'corrected'),
			ends: /5 of 9\. That is too close to tell\.$/
		}
	];
	const CURVES: { name: string; fit: Fit; labelled?: boolean }[] = [
		{ name: 'clear', fit: rising(22, 8, 16) },
		...NOT_SHOWN,
		{ name: 'chosen', fit: newest(judge, 'check_happened') },
		{ name: 'mixed', fit: judge.find((f) => f.axis === 'reaction' && f.decision === 'kept')! },
		{ name: 'hard', fit: newest(judge, 'backed_by_a_check') },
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
			await expect(words(name)).not.toMatch(/chosen|learning curve|better|improved|\bup\b(?! to)/i);
			await expect(part(name, 'wash')).toHaveLength(0);
		}
		await expect(words('preview')).toContain('Preview, no model made');

		// Without a clear lead no colour, mark or word says that a model learned something, chosen or not.
		await expect(hasModel('clear')).toBe(true);
		await expect(part('clear', 'wash')).toHaveLength(1);
		await expect(words('clear')).toMatch(/22 of 24 right\. .* gets up to 16 of 24\.$/);
		await expect(words('clear')).not.toMatch(/better|learned(?! from)/);
		for (const { name, ends } of NOT_SHOWN) {
			await expect(hasModel(name)).toBe(false);
			await expect(part(name, 'wash')).toHaveLength(0);
			await expect(words(name)).toMatch(ends);
		}
		for (const name of ['no_figure', 'perhaps_not_the_most']) {
			await expect(part(name, 'same')).toHaveLength(0);
			await expect(of(name).querySelector('.edge-line')).toBeNull();
			await expect(of(name).querySelector('.curve__plot')?.textContent).not.toContain(
				'always the same answer'
			);
		}
		await expect(part('small_lead', 'same')).toHaveLength(1);

		// Both points stand on the edge of the grey area.
		await expect(words('nothing_learned')).toContain(
			'16 of 24 right. Always giving the same answer gets up to 16 of 24, so nothing is learned yet.'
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
		await expect(part('nothing_learned', 'missing')).toHaveLength(1);
		await expect(words('nothing_learned')).toContain('too few');
		await expect(words('nothing_learned')).toContain(
			'25%: nothing can be learned from so few cases'
		);

		// Only enough cases that all stand for the point give a percentage.
		await expect(part('chosen', 'share').map((text) => text.textContent?.trim())).toEqual(['88%']);
		for (const name of ['mixed', 'hard', 'under_ten', 'preview', 'nothing_learned'])
			await expect(part(name, 'share')).toHaveLength(0);
		await expect(part('hard', 'same')).toHaveLength(0);
		await expect(words('hard')).toMatch(
			/15 of 21 hard or partial cases right\. There is no figure/
		);

		// The percentages have a column of their own, and end at one line.
		const cells = [...of('chosen').querySelectorAll('tbody tr')].map((row) => row.children[0]!);
		await expect(cells.map((cell) => cell.textContent)).toEqual(['25%', '50%', '100%']);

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
				<div data-curve={name}><ProgressCurve {fit} {name} {labelled} {selected} /></div>
			{/each}
		</div>
	{/snippet}
</Story>
