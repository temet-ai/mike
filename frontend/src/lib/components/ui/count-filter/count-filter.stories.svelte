<script module lang="ts">
	import { CircleCheck, CircleDashed, CircleOff } from '@lucide/svelte';
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import CountFilter, { type CountFilterItem } from './count-filter.svelte';

	const { Story } = defineMeta({
		title: 'UI/CountFilter',
		component: CountFilter,
		tags: ['autodocs']
	});

	const onValueChange = fn();
	const ITEMS: CountFilterItem[] = [
		{ value: 'all', label: 'All', count: 1204 },
		{
			value: 'done',
			label: 'Done',
			count: 0,
			icon: CircleCheck,
			iconColor: 'var(--status-success-fg)'
		},
		{ value: 'open', label: 'Open', count: 1198, icon: CircleDashed },
		{ value: 'off', label: 'Off', count: 6, icon: CircleOff }
	];
	let value = $state('all');
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		value = 'all';
		const canvas = within(canvasElement);
		const group = canvas.getByRole('group', { name: 'State' });
		const all = within(group).getByRole('button', { name: 'All 1,204' });
		const done = within(group).getByRole('button', { name: 'Done 0' });
		await expect(all).toHaveAttribute('aria-pressed', 'true');
		const before = group.getBoundingClientRect().width;
		done.focus();
		await userEvent.keyboard('{Enter}');
		await expect(done).toHaveAttribute('aria-pressed', 'true');
		await expect(all).toHaveAttribute('aria-pressed', 'false');
		await expect(onValueChange).toHaveBeenCalledWith('done');
		await expect(group.getBoundingClientRect().width).toBe(before);
	}}
>
	{#snippet template()}
		<div class="bg-[var(--surface-card)] p-4">
			<CountFilter items={ITEMS} bind:value aria-label="State" {onValueChange} />
		</div>
	{/snippet}
</Story>
