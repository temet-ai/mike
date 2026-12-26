<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, waitFor, within } from 'storybook/test';
	import type { BlindState } from '$lib/api/blindChecks';
	import { longCheckFixture } from './__fixtures__/blindChecks';
	import CheckReply from './CheckReply.svelte';

	const { Story } = defineMeta({
		title: 'Blind checks/CheckReply',
		component: CheckReply,
		tags: ['autodocs']
	});
	const check = longCheckFixture();
	let now = $state.raw<BlindState>({ state: 'waiting' });
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		now = { state: 'waiting' };
		const canvas = within(canvasElement);
		const list = canvas.getByRole('group', { name: 'Lines to type' });
		const lines = [...list.querySelectorAll<HTMLElement>('.line__words')];
		await expect(lines.map((line) => line.textContent)).toEqual(
			check.answers.map(({ answer }) => `blind check 14: ${answer}`)
		);
		await expect(canvas.queryAllByRole('button')).toEqual([]);
		await expect(canvas.queryAllByRole('link')).toEqual([]);
		await expect(
			canvas.getByText('If you already know what mike decided, answer unsure.')
		).toBeVisible();
		await expect(list.scrollHeight).toBeGreaterThan(list.clientHeight);
		// It says how many lines are still to come, until the last one is in view.
		await waitFor(() => expect(canvas.getByText(/\d more/)).toBeVisible());
		list.scrollTop = list.scrollHeight;
		await waitFor(() => expect(canvas.queryByText(/\d more/)).toBeNull());
		list.scrollTop = 0;

		const tops = () => lines.map((line) => line.getBoundingClientRect().top);
		const before = tops();
		now = { state: 'stored', answer: 'm2', at: null, record_id: null };
		await waitFor(() => expect(canvas.getByText('stored')).toBeInTheDocument());
		await expect(canvasElement.querySelectorAll('[data-given]')).toHaveLength(1);
		await expect(tops()).toEqual(before);
		await expect(canvas.getByText(/Type one of these lines/).parentElement).toHaveAttribute(
			'data-over'
		);
	}}
>
	{#snippet template()}
		<div class="flex h-[420px] w-[480px] flex-col bg-[var(--surface-card)]">
			<CheckReply number={14} session={check.session} answers={check.answers} state={now} />
		</div>
	{/snippet}
</Story>
