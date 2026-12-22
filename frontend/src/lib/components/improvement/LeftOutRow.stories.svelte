<!--
One check that found something: the closed band, then opened, with both texts whole.
-->
<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import LeftOutRow from './LeftOutRow.svelte';
	import { OLDER_FIND } from '$lib/test-support/finishChecksFixtures';

	const { Story } = defineMeta({
		title: 'Improvement/LeftOutRow',
		component: LeftOutRow,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	args={{ find: OLDER_FIND }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const row = canvas.getByRole('button', { name: /Print the winter sheet/ });
		await expect(row).toHaveAttribute('aria-expanded', 'false');
		await expect(canvas.queryByText(OLDER_FIND.asks)).not.toBeInTheDocument();

		await userEvent.click(row);
		await waitFor(() => expect(canvas.getByText(OLDER_FIND.asks)).toBeVisible());
		await expect(canvas.getByText(OLDER_FIND.missing)).toBeVisible();
		await expect(canvas.getByRole('link')).toHaveAttribute(
			'href',
			`/sessions/${OLDER_FIND.session_id}`
		);
	}}
/>
