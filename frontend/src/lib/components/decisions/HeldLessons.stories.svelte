<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { heldFixture, heldLaterFixture } from '$lib/decisions/__fixtures__/held';
	import HeldLessons from './HeldLessons.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/HeldLessons',
		component: HeldLessons,
		tags: ['autodocs']
	});
	const comparisons = [
		...heldLaterFixture(),
		...heldFixture().filter((one) => one.measure === 'did_it_later' || one.scope !== 'all')
	];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('More often when sent')).toBeVisible();
		await expect(canvas.getByText('+25 points, 95% interval +10 to +40')).toBeVisible();
		await expect(canvas.getByText('Too few sessions yet (6 of 30)')).toBeVisible();
		await expect(canvas.getByText('one side has more outcomes that were not seen')).toBeVisible();
		await expect(canvas.getByText('7 of 15 seen')).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="w-[1138px] bg-[var(--surface-card)] p-4">
			<HeldLessons {comparisons} />
		</div>
	{/snippet}
</Story>
