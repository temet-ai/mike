<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { recordFixture } from '$lib/decisions/__fixtures__/records';
	import RecordEvidence from './RecordEvidence.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/RecordEvidence',
		component: RecordEvidence,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByRole('listitem')[0]).toHaveTextContent(
			'Proven wrong. Right answer: m2'
		);
		await expect(canvas.getByText('Points to right')).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="w-[600px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<RecordEvidence later={recordFixture().later} />
			</div>
		</div>
	{/snippet}
</Story>
