<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import { needsOf, PROGRESS_POINTS } from '$lib/decisions/__fixtures__/progress';
	import { byPhase } from '$lib/decisions/learning';
	import ProgressNeeds from './ProgressNeeds.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/ProgressNeeds',
		component: ProgressNeeds,
		tags: ['autodocs']
	});
	const question = { variant: 'mail_reply_link_v1', axis: 'which' };
	const lessons = byPhase(PROGRESS_POINTS.lesson_supply().fits[0]?.requirements ?? []);
	const onMore = fn();
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const [stack, first] = [
			...canvasElement.querySelectorAll<HTMLElement>('[data-slot="progress-needs"]')
		];
		if (!stack || !first) throw new Error('Nothing is drawn');
		const lines = [...stack.querySelectorAll('li')].map((li) =>
			li.textContent?.replace(/\s+/g, ' ').trim()
		);
		await expect(lines).toHaveLength(3);
		await expect(lines[0]).toMatch(/^To train 9 of 30/);
		await userEvent.click(within(stack).getByRole('button', { name: '5 more in the fit' }));
		await expect(onMore).toHaveBeenCalledTimes(1);
		await expect(within(first).getByText('needs 30')).toBeVisible();
		await expect(first.querySelectorAll('[data-slot="share-bar"]')).toHaveLength(2);
		await expect(within(first).getByText('met')).toBeInTheDocument();
	}}
>
	{#snippet template()}
		<div class="flex w-[914px] flex-col gap-6 bg-[var(--surface-card)] p-4">
			<div class="w-[320px]">
				<ProgressNeeds needs={lessons} fitted layout="stack" {onMore} />
			</div>
			<ProgressNeeds needs={byPhase(needsOf(question, 14, 20, null))} fitted={false} layout="row" />
		</div>
	{/snippet}
</Story>
