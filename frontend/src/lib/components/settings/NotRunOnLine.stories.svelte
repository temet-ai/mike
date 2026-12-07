<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { within, expect } from 'storybook/test';
	import NotRunOnLine from './NotRunOnLine.svelte';

	const { Story } = defineMeta({
		title: 'Routes/Settings/detail/NotRunOnLine',
		component: NotRunOnLine,
		tags: ['autodocs']
	});
</script>

<Story
	name="Two machines cannot run it"
	args={{
		rows: [
			{
				machine_uuid: '2b7d1e40-6c3a-4f81-9d25-a0e8c4b7f612',
				name: 'infra',
				reason: 'cli:agy reads false: not logged in'
			},
			{
				machine_uuid: '9f40c2a7-1e6b-4d38-b5a9-7c3e0d2f8b41',
				name: '',
				reason: 'cli:agy reads false: not installed'
			}
		]
	}}
	play={async ({ canvasElement }) => {
		const line = within(canvasElement).getByRole('status');
		await expect(line).toHaveTextContent(
			'Not used on infra: cli:agy reads false: not logged in; 9f40c2a7: cli:agy reads false: not installed'
		);
	}}
/>
