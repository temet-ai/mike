<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, waitFor, within } from 'storybook/test';
	import { NOW } from '$lib/decisions/__fixtures__/points';
	import { PROGRESS_POINTS } from '$lib/decisions/__fixtures__/progress';
	import { firstChoice, questionsOf } from '$lib/decisions/progress';
	import ProgressFits from './ProgressFits.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/ProgressFits',
		component: ProgressFits,
		tags: ['autodocs']
	});
	const judge = PROGRESS_POINTS.turn_judge();
	const lessons = PROGRESS_POINTS.skill_trigger();
	const cases = [judge, lessons].flatMap((point) =>
		questionsOf(point)
			.filter((question) => question.group === 'tested')
			.map((question) => ({ ...question, selected: point.learned.selected }))
	);
	const chosen = $state(
		Object.fromEntries(cases.map(({ key, fits }) => [key, firstChoice(fits)?.key ?? '']))
	);
	const onChoose = fn();
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const group = (name: string) =>
			within(within(canvasElement).getByRole('group', { name: new RegExp(`^Fits of ${name},`) }));
		const pressed = (name: string) =>
			group(name)
				.getAllByRole('button')
				.findIndex((button) => button.getAttribute('aria-pressed') === 'true');

		await expect(group('shipment_happened').getAllByRole('button')).toHaveLength(20);
		await expect(pressed('shipment_happened')).toBe(19);
		const bars = [...canvasElement.querySelectorAll('[data-bar]')].map((bar) =>
			bar.getAttribute('data-bar')
		);
		for (const kind of ['chosen', 'past', 'not_chosen', 'few', 'none'])
			await expect(bars).toContain(kind);

		// Percentages over the bars, their cases under them, and no percentage under 10 cases.
		const drawn = (name: string) => {
			const chart = canvasElement
				.querySelector(`[aria-label^="Fits of ${name},"]`)
				?.closest('[data-slot="progress-fits"]');
			return [...(chart?.querySelectorAll('.bars text') ?? [])].map((t) => t.textContent?.trim());
		};
		await expect(drawn('done')).toEqual(['69%', '69%', '21 Dec', '36 cases']);
		await expect(drawn('corrected')).toEqual(['23 Dec', '9 cases']);
		const filled = [...canvasElement.querySelectorAll('g[data-bar="chosen"]')];
		await expect(filled).toHaveLength(2);

		// By mouse
		const slot = group('check_happened').getByRole('button', {
			name: '16 December, chosen, later replaced. Before 38 of 52, after 44 of 52.'
		});
		await userEvent.hover(slot);
		const page = within(canvasElement.ownerDocument.body);
		await waitFor(() => expect(page.getByText('Chosen, later replaced')).toBeVisible());
		await userEvent.click(slot);
		await expect(pressed('check_happened')).toBe(2);

		// By keyboard: the arrows move, and Enter chooses.
		await userEvent.keyboard('{Home}');
		await expect(group('check_happened').getAllByRole('button')[0]).toHaveFocus();
		await userEvent.keyboard('{ArrowRight}');
		await expect(pressed('check_happened')).toBe(2);
		await userEvent.keyboard('{Enter}');
		await expect(pressed('check_happened')).toBe(1);
		await expect(onChoose).toHaveBeenCalledTimes(2);

		await expect(within(canvasElement).getByText('Chosen, later replaced')).toBeVisible();
		const rows = group('applicable').getAllByRole('button');
		await expect(rows).toHaveLength(5);
		rows[0]?.focus();
		await userEvent.keyboard('{ArrowDown} ');
		await expect(pressed('applicable')).toBe(1);
		await expect(within(canvasElement).getByText('2 more under Fits')).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="flex w-[352px] flex-col gap-6 bg-[var(--surface-card)] p-4">
			{#each cases as question (question.key)}
				<ProgressFits
					fits={question.fits}
					width={320}
					chosen={chosen[question.key] ?? ''}
					name={question.axis}
					now={NOW}
					selected={question.selected}
					onChoose={(key) => {
						chosen[question.key] = key;
						onChoose(key);
					}}
				/>
			{/each}
		</div>
	{/snippet}
</Story>
