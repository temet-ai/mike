<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, within } from 'storybook/test';
	import { detailFixture, NOW } from '$lib/decisions/__fixtures__/points';
	import PointLearning from './PointLearning.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/PointLearning',
		component: PointLearning,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const fits = within(canvas.getByRole('table', { name: 'Fits' }));
		// The date beside a question opens its fit in the table and goes there.
		const question = canvasElement.querySelector<HTMLElement>('[data-question$="/corrected"]')!;
		await userEvent.click(within(question).getByRole('button', { name: /^26 Dec / }));
		const open = await fits.findByRole('button', { expanded: true });
		await expect(open).toHaveFocus();
		await expect(fits.getByText('Difference +15 points, 97.5% interval +6 to +24')).toBeVisible();
		await expect(fits.getByRole('table', { name: 'Learning curve' })).toBeVisible();
		await expect(fits.getByRole('region', { name: 'Stored figures' })).toBeVisible();
		await expect(canvas.getAllByText('Reversed')).toHaveLength(2);
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<PointLearning point={detailFixture('turn_judge')} now={NOW} />
			</div>
		</div>
	{/snippet}
</Story>
