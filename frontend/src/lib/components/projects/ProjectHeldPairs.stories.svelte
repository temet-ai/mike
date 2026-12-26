<!--
The line about pairs kept back, with its question: turned down once, refused once by mike, then answered.
-->
<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import ProjectHeldPairs from './ProjectHeldPairs.svelte';

	const REFUSED = 'mike keeps its data in a local file now, so nothing was stored';

	const { Story } = defineMeta({
		title: 'Projects/ProjectHeldPairs',
		component: ProjectHeldPairs,
		tags: ['autodocs']
	});
</script>

<script lang="ts">
	let count = $state(2);
	let shown = $state(false);
	let asked = $state(0);

	async function show(): Promise<string | null> {
		asked += 1;
		if (asked === 1) return REFUSED;
		count = 0;
		shown = true;
		return null;
	}
</script>

<Story
	name="Kept back, then shown"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const page = within(document.body);
		const open = async () => {
			await userEvent.click(canvas.getByRole('button', { name: 'Show them anyway' }));
			return within(await page.findByRole('dialog', { name: 'Show the pairs kept back?' }));
		};
		await expect(canvas.getByRole('status')).toHaveTextContent(
			'At least 2 pairs of projects are kept back for a blind check, whether or not they are duplicates.'
		);

		const place = canvasElement.querySelector('[data-slot="project-held-pairs"]')!;
		const height = place.getBoundingClientRect().height;

		// Turned down: nothing is asked of mike.
		let dialog = await open();
		const warning = dialog.getByText(/No pair kept back now can be used for a blind check/);
		await waitFor(() => expect(warning).toBeVisible());
		await userEvent.click(dialog.getByRole('button', { name: 'Keep them back' }));
		await waitFor(() => expect(page.queryByRole('dialog')).not.toBeInTheDocument());
		await expect(canvas.getByTestId('asked')).toHaveTextContent('0');

		dialog = await open();
		await userEvent.click(dialog.getByRole('button', { name: 'Show them' }));
		const showThem = dialog.getByRole('button', { name: 'Show them' });
		const refusal = await dialog.findByRole('alert');
		await expect(refusal).toHaveTextContent(REFUSED);
		const { lineHeight } = getComputedStyle(refusal);
		await expect(refusal.parentElement!.clientHeight).toBeGreaterThanOrEqual(
			Math.floor(2 * parseFloat(lineHeight))
		);
		await userEvent.click(showThem);
		await waitFor(() => expect(page.queryByRole('dialog')).not.toBeInTheDocument());
		await expect(place.getBoundingClientRect().height).toBe(height);
		await expect(canvas.getByRole('status')).toHaveTextContent(
			'No pair is kept back any more. The list shows all that mike suggests for now.'
		);
		await expect(
			canvas.queryByRole('button', { name: 'Show them anyway' })
		).not.toBeInTheDocument();
		await waitFor(() => expect(canvas.getByRole('status')).toHaveFocus());
	}}
>
	{#snippet template()}
		<!-- As wide as the card on the projects page at 1440. -->
		<div class="w-[1100px]">
			<ProjectHeldPairs {count} {shown} listed={1} onShow={show} />
			<span class="sr-only" data-testid="asked">{asked}</span>
		</div>
	{/snippet}
</Story>
