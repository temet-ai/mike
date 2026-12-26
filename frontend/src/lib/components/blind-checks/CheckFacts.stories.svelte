<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, waitFor, within } from 'storybook/test';
	import { checkFixture } from './__fixtures__/blindChecks';
	import CheckFacts from './CheckFacts.svelte';

	const { Story } = defineMeta({
		title: 'Blind checks/CheckFacts',
		component: CheckFacts,
		tags: ['autodocs']
	});
	const nothing = { facts: {}, missing: [], cut: [] };
	let check =
		$state.raw<Pick<ReturnType<typeof checkFixture>, 'facts' | 'missing' | 'cut'>>(checkFixture());
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		check = nothing;
		const canvas = within(canvasElement);
		await waitFor(() => expect(canvas.getByText('No facts were given.')).toBeVisible());
		await expect(canvas.queryByText('Partly taken out')).toBeNull();
		await expect(canvas.queryByText('Empty')).toBeNull();
		check = checkFixture();
		await waitFor(() => expect(canvas.getByText('Partly taken out')).toBeVisible());
		await expect(canvas.getByText('Empty').nextElementSibling).toHaveTextContent('previous_note');
		await expect(canvas.getByText('go on then')).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="w-[658px] bg-[var(--surface-card)]">
			<CheckFacts {check} />
		</div>
	{/snippet}
</Story>
