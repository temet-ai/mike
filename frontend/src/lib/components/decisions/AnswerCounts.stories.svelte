<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import AnswerCounts from './AnswerCounts.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/AnswerCounts',
		component: AnswerCounts,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('94')).toBeVisible();
		await expect(canvas.getByText('53 wrong')).toBeVisible();
		await expect(canvas.getAllByText(/wrong/)).toHaveLength(1);
	}}
>
	{#snippet template()}
		<div class="w-[600px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<AnswerCounts
					answers={[
						{ answer: 'm1', right: 94, wrong: 0 },
						{ answer: 'm2', right: 0, wrong: 0 },
						{ answer: 'none', right: 76, wrong: 53 }
					]}
				/>
			</div>
		</div>
	{/snippet}
</Story>
