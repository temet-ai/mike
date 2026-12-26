<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import { resolve } from '$app/paths';
	import { recordsFixture } from '$lib/decisions/__fixtures__/records';
	import PointRecords from './PointRecords.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/PointRecords',
		component: PointRecords,
		tags: ['autodocs']
	});

	const [onShow, onNewer, onMore] = [fn(), fn(), fn()];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByRole('row')).toHaveLength(7);
		await expect(canvas.getByText('Timed out')).toBeVisible();
		const session = canvas.getAllByRole('link', { name: 'Rework the search page' })[0]!;
		const box = session.getBoundingClientRect();
		await expect(document.elementFromPoint(box.left + 4, box.top + 4)).toBe(session);
		await userEvent.click(canvas.getByRole('button', { name: '12 newer' }));
		await userEvent.click(canvas.getByRole('button', { name: 'Load more' }));
		await userEvent.click(canvas.getByRole('button', { name: 'Failed' }));
		await expect(onNewer).toHaveBeenCalled();
		await expect(onMore).toHaveBeenCalled();
		await expect(onShow).toHaveBeenCalledWith('failed');
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<PointRecords
					lines={recordsFixture().records}
					show="wrong"
					days={7}
					newer={12}
					hasMore
					hrefOf={(id) =>
						resolve('/decisions/[point]/[record]', {
							point: 'mail_reply_link',
							record: String(id)
						})}
					{onShow}
					{onNewer}
					{onMore}
				/>
			</div>
		</div>
	{/snippet}
</Story>
