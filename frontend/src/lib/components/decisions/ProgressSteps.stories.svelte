<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import type { Fit } from '$lib/api/decisions';
	import { PROGRESS_POINTS } from '$lib/decisions/__fixtures__/progress';
	import ProgressSteps from './ProgressSteps.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/ProgressSteps',
		component: ProgressSteps,
		tags: ['autodocs']
	});
	const fits: Fit[] = [
		...PROGRESS_POINTS.mail_reply_link().fits,
		...PROGRESS_POINTS.lesson_supply().fits
	];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const cells = (name: string, row: number) =>
			[
				...(within(canvas.getByRole('table', { name })).getAllByRole('row')[row]?.children ?? [])
			].map((cell) => cell.textContent?.trim());
		await expect(cells('Learning curve', 3)).toEqual([
			'100% of the sessions',
			'176',
			'300',
			'53 of 60',
			'88%',
			'33 of 60',
			'0.34',
			'52',
			'60',
			''
		]);
		await expect(cells('Preview', 1)).toEqual([
			'25% of the sessions',
			'3',
			'8',
			'',
			'',
			'',
			'',
			'',
			'',
			'Nothing can be learned from so few cases.'
		]);
		await expect(cells('Preview', 3).slice(3, 6)).toEqual(['16 of 24', '', '16 of 24']);
		await expect(canvas.getByText('No curve was recorded for this fit.')).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="w-[1138px] bg-[var(--surface-card)] p-4">
			{#each fits as fit (fit.key)}<ProgressSteps {fit} />{/each}
		</div>
	{/snippet}
</Story>
