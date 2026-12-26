<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, within } from 'storybook/test';
	import { NOW } from '$lib/decisions/__fixtures__/points';
	import { countsFixture, LONG_NAME, manySessionsFixture } from './__fixtures__/blindChecks';
	import CheckDraw from './CheckDraw.svelte';

	const { Story } = defineMeta({
		title: 'Blind checks/CheckDraw',
		component: CheckDraw,
		tags: ['autodocs']
	});

	let session = $state('');
	let point = $state('');
	let refusal = $state<string | null>(null);
	const points = countsFixture();
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const draw = canvas.getByRole('button', { name: 'Draw a check' });
		await expect(draw).toBeDisabled();
		const radios = canvas.getAllByRole('radio');
		await expect(radios).toHaveLength(24);
		await userEvent.click(radios[1] as HTMLElement);
		await expect(radios[1]).toBeChecked();
		await expect(draw).toBeDisabled();
		const select = canvas.getByRole('combobox', { name: 'Point' });
		await expect(within(select).getByRole('option', { name: 'Turn judge' })).toBeInTheDocument();
		await userEvent.selectOptions(select, 'prod_detect');
		await expect(select).toHaveDisplayValue('Prod detection, 4 answered');
		await expect(canvas.getByText('Is this message only a nudge to carry on?')).toBeVisible();

		const name = canvas.getByText(LONG_NAME);
		await expect(name.scrollWidth).toBeLessThanOrEqual(name.clientWidth + 1);
		const top = draw.getBoundingClientRect().top;
		await userEvent.click(draw);
		await expect(canvas.getByRole('alert')).toHaveTextContent('No check was drawn: None is left.');
		await expect(draw.getBoundingClientRect().top).toBe(top);
		await expect(radios[1]).toBeChecked();
	}}
>
	{#snippet template()}
		<div class="w-[1138px] bg-[var(--surface-card)]">
			<CheckDraw
				sessions={manySessionsFixture()}
				{points}
				{session}
				{point}
				busy={false}
				{refusal}
				now={NOW}
				onChoose={(choice) => {
					session = choice.session ?? '';
					point = choice.point ?? '';
				}}
				onDraw={() => (refusal = 'No check was drawn: None is left.')}
				onSessions={() => {}}
				onPoints={() => {}}
			/>
		</div>
	{/snippet}
</Story>
