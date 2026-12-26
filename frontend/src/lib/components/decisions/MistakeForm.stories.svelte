<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import type { Review, ReviewBody } from '$lib/api/decisions';
	import { recordFixture, reviewFixture } from '$lib/decisions/__fixtures__/records';
	import MistakeForm from './MistakeForm.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/MistakeForm',
		component: MistakeForm,
		tags: ['autodocs']
	});

	let reviews = $state<Review[]>([]);
	const onSave = fn();
	const NOT_KEPT = 'mike runs on its local fallback database. So nothing was stored.';
	let refused = $state<string | null>(null);
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		reviews = [];
		refused = NOT_KEPT;
		const save = await canvas.findByRole('button', { name: 'Save' });
		await expect(save).toBeDisabled();
		await userEvent.click(canvas.getByRole('radio', { name: 'Right answer' }));
		await userEvent.selectOptions(canvas.getByRole('combobox', { name: 'The right answer' }), 'm2');
		await userEvent.selectOptions(canvas.getByRole('combobox', { name: 'Cause' }), 'wording');
		const change = canvas.getByRole('textbox', { name: 'Change made' });
		await userEvent.type(change, 'reworded the question');
		await userEvent.click(save);
		await expect(await canvas.findByRole('alert')).toHaveTextContent(NOT_KEPT);
		await expect(canvas.getByRole('radio', { name: 'Right answer' })).toBeChecked();
		await expect(canvas.getByRole('combobox', { name: 'The right answer' })).toHaveValue('m2');
		await expect(canvas.getByRole('combobox', { name: 'Cause' })).toHaveValue('wording');
		await expect(change).toHaveValue('reworded the question');
		refused = null;
		await userEvent.click(save);
		await expect(onSave).toHaveBeenCalledWith({
			question_key: 'parent',
			corrected: 'm2',
			cause: 'wording',
			remedy: 'reworded the question'
		} satisfies ReviewBody);
		await userEvent.click(await canvas.findByRole('button', { name: 'Remove' }));
		await expect(canvas.getByText('Remove this review?')).toBeVisible();
		await userEvent.click(canvas.getByRole('button', { name: 'Remove' }));
		await expect(await canvas.findByRole('button', { name: 'Save' })).toBeDisabled();
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<MistakeForm
					questions={recordFixture().questions}
					{reviews}
					onSave={async (body) => {
						onSave(body);
						if (refused !== null) return refused;
						reviews = [reviewFixture()];
						return null;
					}}
					onRemove={async () => {
						reviews = [];
						return null;
					}}
				/>
			</div>
		</div>
	{/snippet}
</Story>
