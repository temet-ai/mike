<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { userEvent, within, expect } from 'storybook/test';
	import MachinesTable from './MachinesTable.svelte';
	import { MACHINES } from '$lib/test-support/stateFixtures';

	const { Story } = defineMeta({
		title: 'Machines/MachinesTable',
		component: MachinesTable,
		tags: ['autodocs']
	});
</script>

<Story
	name="Five machines"
	args={{ machines: MACHINES, now: Date.now() }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('omit')).toBeInTheDocument();
		await expect(canvas.getByText('ha')).toBeInTheDocument();
		await userEvent.click(canvas.getByRole('button', { name: /^mac$/i }));
		await expect(canvas.getAllByRole('row').length).toBeGreaterThan(5);
	}}
>
	{#snippet template(args)}
		<div style="max-width: 1240px; padding: 12px;">
			<MachinesTable {...args} />
		</div>
	{/snippet}
</Story>
