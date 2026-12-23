<!--
"What sessions had left out" in the four states the operator named: a week with finds, a week with
none, no checks yet, and a find so long that it fills several screens. Each story opens a row where
there is one and checks that both texts are there from the first word to the last.
-->
<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, waitFor, within } from 'storybook/test';
	import LeftOut from './LeftOut.svelte';
	import {
		LONG_FIND,
		NO_CHECKS,
		WEEK_WITH_FINDS,
		WEEK_WITH_NONE
	} from '$lib/test-support/finishChecksFixtures';

	const onShowOlder = fn(async () => {});

	const { Story } = defineMeta({
		title: 'Improvement/LeftOut',
		component: LeftOut,
		tags: ['autodocs'],
		args: { error: null, onRetry: () => {}, onShowOlder }
	});
</script>

<Story
	name="Default"
	args={{ checks: WEEK_WITH_FINDS }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('27 of 39 checks')).toBeVisible();
		const weeks = canvas.getAllByTestId('left-out-week');
		await expect(weeks).toHaveLength(12);
		await expect(weeks.at(-1)).toHaveTextContent(/27\s*of 39\s*16 Dec/);

		const [first] = WEEK_WITH_FINDS.found;
		await expect(canvas.getAllByRole('link')).toHaveLength(WEEK_WITH_FINDS.found.length);
		await expect(canvas.getByRole('link', { name: first!.session_title! })).toHaveAttribute(
			'href',
			`/sessions/${first!.session_id}`
		);
		await expect(canvas.getByRole('link', { name: 'Untitled session' })).toBeVisible();

		const row = canvas.getByRole('button', { name: /^Two things were missing\./ });
		await expect(row).toHaveAccessibleDescription(/Rename the booking button.*harbour-site/);
		await userEvent.click(row);
		await expect(row).toHaveAttribute('aria-expanded', 'true');
		const opened = canvas.getAllByRole('article')[0]!;
		await expect(within(opened).getByText(/keep the icon\.$/)).toBeInTheDocument();
		await expect(
			within(opened).getByText(/Add a berth map to the booking form/)
		).toBeInTheDocument();
		await waitFor(() => expect(within(opened).getByText(/arrival\.md/)).toBeVisible());

		await userEvent.click(canvas.getByRole('button', { name: 'Show older' }));
		await expect(onShowOlder).toHaveBeenCalled();
	}}
/>

<Story
	name="A week with none"
	args={{ checks: WEEK_WITH_NONE }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('0 of 12 checks')).toBeVisible();
		await expect(canvas.getByText('3 of 3 shown, newest first')).toBeVisible();
		await expect(canvas.queryByRole('button', { name: 'Show older' })).not.toBeInTheDocument();
	}}
/>

<Story
	name="No checks yet"
	args={{ checks: NO_CHECKS }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(
			canvas.getByText('No session was checked before it stopped in the last 12 weeks.')
		).toBeVisible();
		await expect(canvas.queryByTestId('left-out-figure')).not.toBeInTheDocument();
	}}
/>

<Story
	name="A very long find"
	args={{ checks: LONG_FIND }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const row = canvas.getByRole('button', { name: /^Nine of the fourteen piers/ });
		await userEvent.click(row);
		const opened = canvas.getByRole('article');
		await waitFor(() => expect(within(opened).getByText('Pier 14')).toBeVisible());
		await expect(within(opened).getByText(/one line for each pier\./)).toBeVisible();
		await expect(within(opened).getByText(/^For pier 1, compare/)).toBeVisible();
		await expect(within(opened).getByText(/^For pier 14, compare.*since when\.$/)).toBeVisible();
	}}
/>
