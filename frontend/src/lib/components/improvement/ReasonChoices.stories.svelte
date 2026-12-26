<!--
Both layouts: in a line, as part of a row whose reasons are plain text until the row is in use, and
in a grid with a reason the person writes himself. The first press of each is refused.
-->
<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import ReasonChoices from './ReasonChoices.svelte';

	const { Story } = defineMeta({
		title: 'Improvement/ReasonChoices',
		component: ReasonChoices,
		tags: ['autodocs']
	});

	const LINE = [
		{ value: 'late', text: 'too late in the year' },
		{ value: 'wet', text: 'too wet a spot' },
		{ value: 'have', text: 'already planted' }
	];
	const GRID = [
		{ value: 'late', text: 'It is too late in the year' },
		{ value: 'wet', text: 'The spot is too wet for it' },
		{ value: 'have', text: 'It is already planted elsewhere' }
	];
	const REFUSED = 'The garden is closed, so nothing was stored.';
	const picked = fn();
</script>

<script lang="ts">
	let lineChosen = $state<string | null>(null);
	let lineError = $state<string | null>(null);
	let gridChosen = $state<string | null>(null);
	let gridError = $state<string | null>(null);
	let gridLocked = $state(false);
	let noteText = $state('');

	function pickInLine(value: string): void {
		picked(value);
		lineChosen = value;
		lineError = lineError === null ? REFUSED : null;
	}

	function pickInGrid(value: string): void {
		picked(value, noteText);
		gridLocked = gridError !== null;
		gridChosen = value;
		gridError = gridError === null ? REFUSED : null;
	}
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		picked.mockClear();
		const canvas = within(canvasElement);
		const height = canvasElement.scrollHeight;

		const line = within(canvas.getByRole('group', { name: 'Not here, because it is' }));
		await userEvent.click(line.getByRole('button', { name: 'too wet a spot' }));
		await expect(picked).toHaveBeenCalledWith('wet');
		await expect(line.getByRole('alert')).toHaveTextContent(REFUSED);
		const marked = line.getByRole('button', { name: /^too wet a spot\s?, chosen$/ });
		await expect(marked).toHaveFocus();
		await expect(getComputedStyle(marked).textTransform).toBe('none');
		await expect(getComputedStyle(marked).fontFamily).toBe(
			getComputedStyle(line.getByText('Not here, because it is')).fontFamily
		);

		const grid = within(canvas.getByRole('group', { name: 'Why not plant it?' }));
		const field = grid.getByRole('textbox', { name: 'Something else, Say why (optional)' });
		await userEvent.type(field, 'The cat sleeps there{Enter}');
		await expect(picked).toHaveBeenLastCalledWith('other', 'The cat sleeps there');
		await expect(grid.getByRole('alert')).toHaveTextContent(REFUSED);
		await expect(field).toHaveValue('The cat sleeps there');

		await userEvent.type(field, '{Enter}');
		await expect(picked).toHaveBeenCalledTimes(3);
		await expect(grid.queryByRole('alert')).not.toBeInTheDocument();
		const send = grid.getByRole('button', { name: /^Save\s?, chosen$/ });
		await expect(send).toHaveAttribute('aria-disabled', 'true');

		// Locked: neither Enter in the field nor a focused reason sends anything more.
		await userEvent.type(field, '{Enter}');
		grid.getByRole('button', { name: 'The spot is too wet for it' }).focus();
		await userEvent.keyboard('{Enter}');
		await expect(picked).toHaveBeenCalledTimes(3);
		await expect(canvasElement.scrollHeight).toBe(height);
	}}
>
	{#snippet template()}
		<div class="flex w-[46rem] flex-col gap-6 bg-[var(--surface-bg)] p-4">
			<div data-answer-row>
				<ReasonChoices
					label="Not here, because it is"
					choices={LINE}
					chosen={lineChosen}
					error={lineError}
					onPick={pickInLine}
				/>
			</div>
			<ReasonChoices
				label="Why not plant it?"
				layout="grid"
				choices={GRID}
				chosen={gridChosen}
				locked={gridLocked}
				error={gridError}
				note={{ label: 'Something else', placeholder: 'Say why (optional)', send: 'Save' }}
				bind:noteText
				onPick={pickInGrid}
				onNote={() => pickInGrid('other')}
			/>
		</div>
	{/snippet}
</Story>
