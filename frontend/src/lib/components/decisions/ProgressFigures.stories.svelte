<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import { NOW } from '$lib/decisions/__fixtures__/points';
	import { PROGRESS_POINTS } from '$lib/decisions/__fixtures__/progress';
	import { firstChoice, questionsOf } from '$lib/decisions/progress';
	import ProgressFigures from './ProgressFigures.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/ProgressFigures',
		component: ProgressFigures,
		tags: ['autodocs']
	});
	const point = PROGRESS_POINTS.turn_judge();
	const onOpenFit = fn();
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const of = (axis: string) => {
			const found = canvasElement.querySelector<HTMLElement>(`[data-axis="${axis}"]`);
			if (!found) throw new Error(`No ${axis}`);
			return found;
		};
		const words = (axis: string) => of(axis).textContent?.replace(/\s+/g, ' ') ?? '';
		await expect(words('check_happened')).toMatch(/Before 74% 61 of 82 ?After 90% 74 of 82/);
		// Only what the chosen model has stands out, because only that is a score of today.
		const colour = (axis: string, word: string) => {
			const figure = of(axis).querySelector(`[data-share="${word}"] .figures__share`);
			return figure ? getComputedStyle(figure).color : '';
		};
		await expect(colour('check_happened', 'After')).not.toBe(colour('check_happened', 'Before'));
		await expect(colour('done', 'After')).toBe(colour('done', 'Before'));
		await expect(words('corrected')).toMatch(/Before 5 of 9 ?After 6 of 9/);
		await expect(words('corrected')).not.toContain('%');
		await expect(words('backed_by_a_check')).toContain('No figure for the point');
		await expect(words('reaction')).toMatch(/too few cases/);
		await expect(words('shipment_happened')).toContain('20 newest fits since 6 Dec');
		await expect(words('finds_fault')).not.toMatch(/chosen|figure/i);
		await userEvent.click(within(of('done')).getByRole('button'));
		await expect(onOpenFit).toHaveBeenCalledWith(
			point.fits.find((fit) => fit.axis === 'done')?.key
		);
	}}
>
	{#snippet template()}
		<div class="grid w-[960px] grid-cols-4 gap-6 bg-[var(--surface-card)] p-4">
			{#each questionsOf(point) as question (question.key)}
				{@const fit = firstChoice(question.fits)}
				{#if fit}
					<div data-axis={question.axis}>
						<ProgressFigures
							{question}
							{fit}
							now={NOW}
							selected={point.learned.selected}
							{onOpenFit}
						/>
					</div>
				{/if}
			{/each}
		</div>
	{/snippet}
</Story>
