<!--
One check that found something: the closed band, then opened, with both texts whole.
-->
<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import LeftOutRow from './LeftOutRow.svelte';
	import { LONG_FIRST_LINE, OLDER_FIND } from '$lib/test-support/finishChecksFixtures';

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
		const row = canvas.getByRole('button', { name: OLDER_FIND.missing });
		await expect(row).toHaveAttribute('aria-expanded', 'false');
		await expect(canvas.queryByText(OLDER_FIND.asks)).not.toBeInTheDocument();

		await userEvent.click(row);
		await waitFor(() => expect(canvas.getByText(OLDER_FIND.asks)).toBeVisible());
		await expect(canvas.getAllByText(OLDER_FIND.missing)).toHaveLength(2);
		await expect(canvas.getByRole('link')).toHaveAttribute(
			'href',
			`/sessions/${OLDER_FIND.session_id}`
		);
	}}
/>

<Story
	name="A long first line"
	args={{ find: LONG_FIRST_LINE }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const [firstLine] = LONG_FIRST_LINE.missing.split('\n');
		await expect(canvas.getByRole('button', { name: firstLine })).toBeVisible();
		await expect(canvas.queryByText(/The sheet by the gate/)).not.toBeInTheDocument();
	}}
/>
