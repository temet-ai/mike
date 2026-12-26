<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, waitFor, within } from 'storybook/test';
	import { detailFixture } from '$lib/decisions/__fixtures__/points';
	import LearnedModels from './LearnedModels.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/LearnedModels',
		component: LearnedModels,
		tags: ['autodocs']
	});
	const NOT_KEPT = 'mike runs on its local fallback database. So nothing was stored.';
	let refused: string | null = null;
	const onTakeBack = fn(async () => refused);
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		onTakeBack.mockClear();
		refused = NOT_KEPT;
		await expect(canvas.getByText('an earlier model')).toBeVisible();
		await userEvent.click(canvas.getByRole('button', { name: 'Take model 12 out of use' }));
		const reason = canvas.getByRole('textbox', { name: 'Reason' });
		await expect(reason).toHaveFocus();
		const confirm = canvas.getByRole('button', { name: 'Take out of use' });
		await expect(confirm).toBeDisabled();
		await userEvent.type(reason, 'It is slow.');
		await userEvent.click(confirm);
		await expect(await canvas.findByText(new RegExp(NOT_KEPT))).toBeVisible();
		await expect(reason).toHaveValue('It is slow.');
		await expect(onTakeBack).toHaveBeenCalledTimes(1);
		refused = null;
		await userEvent.click(confirm);
		await waitFor(() => expect(canvas.queryByRole('textbox', { name: 'Reason' })).toBeNull());
		await expect(onTakeBack).toHaveBeenCalledTimes(2);
	}}
>
	{#snippet template()}
		<div class="w-[1138px] bg-[var(--surface-card)] p-4">
			<LearnedModels learned={detailFixture('turn_judge').learned} {onTakeBack} />
		</div>
	{/snippet}
</Story>
