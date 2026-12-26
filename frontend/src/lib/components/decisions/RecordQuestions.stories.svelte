<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, waitFor, within } from 'storybook/test';
	import { severalQuestionsFixture } from '$lib/decisions/__fixtures__/records';
	import RecordQuestions from './RecordQuestions.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/RecordQuestions',
		component: RecordQuestions,
		tags: ['autodocs']
	});

	let plain = $state(false);
	const shown = $derived.by(() => {
		const record = severalQuestionsFixture();
		if (!plain) return record;
		const items = (record.items ?? []).map((item) => ({
			...item,
			used: item.model_answer,
			compared: []
		}));
		return { ...record, items };
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByRole('rowheader')).toHaveLength(3);
		await expect(canvas.getByText('The reason was not recorded.')).toBeVisible();
		await expect(canvas.getAllByText('none for this question')).toHaveLength(3);
		await expect(canvas.getByText('no 17%')).toBeVisible();
		await expect(canvas.getByRole('columnheader', { name: 'Reason' })).toBeVisible();
		plain = true;
		await waitFor(() => expect(canvas.queryByRole('columnheader', { name: 'Reason' })).toBeNull());
		await expect(canvas.getAllByRole('rowheader')).toHaveLength(3);
		plain = false;
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<RecordQuestions record={shown} />
			</div>
		</div>
	{/snippet}
</Story>
