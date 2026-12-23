<!--
One turn behind a finding or a lesson: a session's own find, closed and then opened with every text
whole; an answer that puts everything in its first paragraph; and a correction that stands alone.
-->
<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import CaseRow from './CaseRow.svelte';
	import { LONG_FIRST_LINE } from '$lib/test-support/finishChecksFixtures';
	import { LESSON_DETAIL_RAW, SIX_CASES } from '$lib/test-support/improvementFixtures';

	const FIND = SIX_CASES[0]!;
	const CORRECTION = LESSON_DETAIL_RAW.cases[0]!;

	const { Story } = defineMeta({
		title: 'Improvement/CaseRow',
		component: CaseRow,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	args={{ of: FIND }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const row = canvas.getByRole('button', { name: /^Two things were missing\..*Download/ });
		await expect(row).toHaveAttribute('aria-expanded', 'false');
		await expect(canvas.queryByText('What it had been asked')).not.toBeInTheDocument();
		await expect(canvas.getByRole('link', { name: FIND.session_title! })).toHaveAttribute(
			'href',
			`/sessions/${FIND.session_id}`
		);

		await userEvent.click(row);
		await waitFor(() => expect(canvas.getByText(/The pictures do not show/)).toBeVisible());
		await expect(canvas.getByText(/Tell me which pages you changed/)).toBeVisible();
		await expect(canvas.getByText(/and its tests pass/)).toBeVisible();
		await expect(canvasElement.textContent).not.toContain('**');
	}}
/>

<Story
	name="A long first line"
	args={{ of: { ...LONG_FIRST_LINE, kind: 'find', said: LONG_FIRST_LINE.missing, answer: null } }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const [firstLine] = LONG_FIRST_LINE.missing.split('\n');
		await expect(canvas.getByRole('button', { name: firstLine })).toBeVisible();
		await expect(canvas.queryByText(/The sheet by the gate/)).not.toBeInTheDocument();
	}}
/>

<Story
	name="Alone"
	args={{ of: CORRECTION, alone: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.queryByRole('button')).not.toBeInTheDocument();
		await expect(canvas.getByText('Your correction')).toBeVisible();
		await expect(canvas.getByText(CORRECTION.said!)).toBeVisible();
		await expect(canvas.getByText(CORRECTION.asks!)).toBeVisible();
	}}
/>
