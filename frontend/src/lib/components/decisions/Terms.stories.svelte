<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';

	import Terms from './Terms.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/Terms',
		component: Terms,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByRole('definition')).toHaveLength(2);
		const long = canvas.getByText(/far_too_long/);
		await expect(long.scrollWidth).toBeLessThanOrEqual(long.clientWidth + 1);
	}}
>
	{#snippet template()}
		<div class="w-[400px] bg-[var(--surface-bg)] p-4">
			<Terms>
				<dt>Answer used by</dt>
				<dd>Prompt assembly and delivery</dd>
				<dt>Question version</dt>
				<dd>a_question_version_with_a_name_that_is_far_too_long_for_one_line_of_this_list</dd>
			</Terms>
		</div>
	{/snippet}
</Story>
