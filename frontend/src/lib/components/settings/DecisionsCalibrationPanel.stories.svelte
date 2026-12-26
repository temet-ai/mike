<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, waitFor, within } from 'storybook/test';
	import DecisionsCalibrationPanel from './DecisionsCalibrationPanel.svelte';
	import {
		SPEND_NO_CEILING,
		SPEND_REACHED,
		SPEND_UNDER,
		calibrationFixture
	} from '$lib/decisions/__fixtures__/calibration';
	import type { DecisionSpend } from '$lib/api/decisions';

	const onModeChange = fn();

	const { Story } = defineMeta({
		title: 'Settings/DecisionsCalibrationPanel',
		component: DecisionsCalibrationPanel,
		tags: ['autodocs'],
		argTypes: { calibration: { control: false } }
	});

	function box(el: Element | null): { top: number; height: number; width: number } {
		if (el === null) throw new Error('Expected an element to measure');
		const r = el.getBoundingClientRect();
		return { top: Math.round(r.top), height: Math.round(r.height), width: Math.round(r.width) };
	}
</script>

<script lang="ts">
	let layerOn = $state(true);
	let spend = $state<DecisionSpend>(SPEND_UNDER);
	let olderServer = $state(false);
	let rowErrors = $state<Record<string, string | null>>({});
	const calibration = $derived({
		...calibrationFixture(layerOn, spend),
		...(olderServer ? { weeks: undefined } : {})
	});
</script>

<Story
	name="Default"
	tags={['interactive']}
	args={{ onModeChange }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const row = (point: string) =>
			canvasElement.querySelector<HTMLElement>(`[data-point="${point}"]`) as HTMLElement;

		const detail = (point: string) =>
			canvasElement.querySelector<HTMLElement>(`[data-point-detail="${point}"]`);
		const cellsOf = (el: Element | null | undefined) =>
			Array.from(el?.querySelectorAll('[role="row"]') ?? []).map((line) =>
				Array.from(line.querySelectorAll('[role="cell"]')).map((cell) => cell.textContent?.trim())
			);
		const search = () => canvas.getByRole('searchbox', { name: 'Filter decision points' });

		// The week header, and rows that say only what differs from the rest.
		await expect(canvas.getAllByRole('columnheader').map((el) => el.textContent?.trim())).toEqual([
			'Right, on labels Jev did not write',
			'Point',
			...['2 Nov', '9 Nov', '16 Nov', '23 Nov', '30 Nov', '7 Dec', '14 Dec', '21 Dec']
		]);
		await expect(row('turn_judge').querySelector('.dcp-mark')).toBeNull();
		await expect(row('prod_detect').textContent).toContain('1 finding');
		await expect(row('weasel_after').textContent).toContain('off');
		await expect(row('gate_blame').textContent).not.toContain('no calls');
		await expect(row('fleet_wake_check').textContent).toContain('no calls');
		await expect(row('fleet_wake_check').querySelector('[data-slot="rate-cell"]')).toBeNull();
		await expect(cellsOf(row('session_judge'))).toHaveLength(2);
		await expect(row('session_judge').textContent).toContain('learned');
		await expect(row('verifier_precheck')).toBeNull();

		// A click anywhere on the row opens it, one at a time, and only the lines are added.
		const table = canvasElement.querySelector('.dcp-table') as HTMLElement;
		await expect(table.scrollWidth).toBe(table.clientWidth);
		const rowBefore = box(row('turn_judge'));
		await userEvent.click(row('turn_judge').querySelectorAll('[role="cell"]')[2] as HTMLElement);
		await expect(box(row('turn_judge'))).toEqual(rowBefore);
		await expect(detail('turn_judge')?.textContent).toContain('Right when the judge was unsure');
		const left = (el: Element) => Math.round(el.getBoundingClientRect().left);
		const lefts = (el: Element) => Array.from(el.querySelectorAll('[role="cell"]')).map(left);
		await expect(
			lefts(detail('turn_judge')?.querySelector('[data-line="calls"]') as Element)
		).toEqual(lefts(row('turn_judge')));

		await userEvent.selectOptions(canvas.getByLabelText('Turn judge mode'), 'shadow');
		await waitFor(() => expect(onModeChange).toHaveBeenCalledWith('turn_judge', 'shadow'));
		await expect(detail('turn_judge')).not.toBeNull();

		await userEvent.click(
			within(row('lesson_supply')).getByRole('button', { name: 'Lesson supply floor' })
		);
		await expect(detail('turn_judge')).toBeNull();
		await expect(detail('lesson_supply')?.textContent).toContain('Holding was right');
		await expect(detail('lesson_supply')?.textContent).toContain('1,271 (99%)');

		await userEvent.click(canvas.getByRole('button', { name: /^Judges/ }));
		await expect(row('turn_judge')).toBeNull();
		await userEvent.click(canvas.getByRole('button', { name: /^Judges/ }));

		await userEvent.click(canvas.getByRole('button', { name: /^No longer asked/ }));
		await expect(cellsOf(row('verifier_precheck'))).toHaveLength(2);
		await userEvent.click(canvas.getByRole('button', { name: /^No longer asked/ }));

		// A filter opens every group with a match, the ended ones too.
		await userEvent.type(search(), 'check');
		await waitFor(() => expect(row('turn_judge')).toBeNull());
		await expect(row('fleet_stop_check')).toBeVisible();
		await expect(row('verifier_precheck')).toBeVisible();
		await userEvent.clear(search());
		await waitFor(() => expect(row('verifier_precheck')).toBeNull());

		// A mode that could not be saved opens its row and says so first.
		rowErrors = { thread_pick: 'the settings store is read-only' };
		await waitFor(() =>
			expect(within(detail('thread_pick') as HTMLElement).getByRole('alert')).toHaveTextContent(
				'Could not save the mode of Thread pick: the settings store is read-only'
			)
		);
		rowErrors = {};
		await waitFor(() => expect(detail('thread_pick')).toBeNull());

		const slot = () => canvasElement.querySelector<HTMLElement>('[data-slot="decisions-spend"]');
		await expect(slot()?.textContent?.replace(/\s+/g, ' ')).toContain(
			'Spent today $0.1800 of $5.00 ceiling'
		);
		await expect(slot()?.textContent).toContain('Last review 17d ago');
		await expect(slot()?.textContent).not.toContain('Daily ceiling reached');
		const slotBefore = box(slot());
		const firstRowTop = box(canvasElement.querySelector('.dcp-scroll')).top;

		spend = SPEND_REACHED;
		await waitFor(() => expect(slot()?.textContent).toContain('Daily ceiling reached'));
		await expect(slot()?.textContent?.replace(/\s+/g, ' ')).toContain(
			"Daily ceiling reached: Jev's points are off until 02:00 SAST."
		);
		await expect(box(slot()).height).toBe(slotBefore.height);
		await expect(box(canvasElement.querySelector('.dcp-scroll')).top).toBe(firstRowTop);

		spend = SPEND_NO_CEILING;
		await waitFor(() => expect(slot()?.textContent).toContain('no daily ceiling'));
		await expect(slot()?.textContent).toContain('$12.5000');
		await expect(box(slot()).height).toBe(slotBefore.height);
		spend = SPEND_UNDER;

		layerOn = false;
		await waitFor(() =>
			expect(canvasElement.querySelector('[data-slot="decisions-off"]')).not.toBeNull()
		);
		await expect(canvasElement.textContent).toContain('no OpenRouter key');
		await expect(canvasElement.querySelector('[data-point="turn_judge"]')).not.toBeNull();
		await expect(canvasElement.textContent).toContain('Earlier weeks are shown below.');
		layerOn = true;

		// A server without the weekly figures leaves the panel waiting, not broken.
		olderServer = true;
		await waitFor(() => expect(canvasElement.querySelector('.dcp-skeleton')).not.toBeNull());
		olderServer = false;
		await waitFor(() => expect(row('turn_judge')).toBeVisible());
	}}
>
	{#snippet template(args)}
		<!-- 872px is the width the settings page gives the card at 1440. -->
		<div style="width: 872px; background: var(--surface-bg);">
			<DecisionsCalibrationPanel
				{...args}
				{calibration}
				{rowErrors}
				now={Date.parse('2026-12-25T08:00:00Z')}
			/>
		</div>
	{/snippet}
</Story>
