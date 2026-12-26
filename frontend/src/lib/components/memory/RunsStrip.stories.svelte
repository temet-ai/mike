<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { within, expect, screen, userEvent, waitFor } from 'storybook/test';
	import RunsStrip from './RunsStrip.svelte';
	import type { ConsolidationRun } from '$lib/api/memoryDecisions';
	import { formatClockAbsolute } from '$lib/time';

	const { Story } = defineMeta({
		title: 'Memory/RunsStrip',
		component: RunsStrip,
		tags: ['autodocs']
	});

	const NOW = new Date('2026-07-29T14:00:00Z').getTime();
	const NEXT_NIGHTLY_AT = '2026-07-30T03:00:00+02:00';

	function innerEdges(el: Element): { left: number; right: number } {
		const box = el.getBoundingClientRect();
		const style = getComputedStyle(el);
		return {
			left: box.left + parseFloat(style.borderLeftWidth) + parseFloat(style.paddingLeft),
			right: box.right - parseFloat(style.borderRightWidth) - parseFloat(style.paddingRight)
		};
	}

	/** The width inside an element's padding that its text does not fill. */
	function emptyWidthBeside(el: Element): number {
		const text = document.createRange();
		text.selectNodeContents(el);
		const inner = innerEdges(el);
		return inner.right - inner.left - text.getBoundingClientRect().width;
	}

	const RUNS: ConsolidationRun[] = [
		{
			id: 3,
			uuid: '018f7000-0000-7000-8000-000000000003',
			kind: 'session',
			trigger: 'schedule',
			status: 'failed',
			started_at: '2026-07-29T13:40:00Z',
			finished_at: '2026-07-29T13:40:04Z',
			error: 'mike stopped before it finished',
			action_count: 0
		},
		{
			id: 4,
			uuid: '018f7000-0000-7000-8000-000000000004',
			kind: 'nightly',
			trigger: 'schedule',
			status: 'failed',
			started_at: '2026-07-29T03:00:30Z',
			finished_at: '2026-07-29T03:00:35Z',
			error: 'one project failed to consolidate',
			action_count: 0
		},
		{
			id: 2,
			uuid: '018f7000-0000-7000-8000-000000000002',
			kind: 'upkeep',
			trigger: 'schedule',
			status: 'completed',
			started_at: '2026-07-29T03:00:00Z',
			finished_at: '2026-07-29T03:00:41Z',
			error: null,
			action_count: 5
		},
		{
			id: 1,
			uuid: '018f7000-0000-7000-8000-000000000001',
			kind: 'gc',
			trigger: 'schedule',
			status: 'partial',
			started_at: '2026-07-27T03:05:00Z',
			finished_at: '2026-07-27T03:05:12Z',
			error: 'embedding service unavailable for 1 of 4 candidates',
			action_count: 3
		}
	];
</script>

<Story
	name="Default"
	args={{ runs: RUNS, nextNightlyAt: NEXT_NIGHTLY_AT, now: NOW }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('Last session run')).toBeInTheDocument();
		const upkeepLabel = canvas.getByText('Last nightly upkeep');
		await expect(upkeepLabel).toBeInTheDocument();
		// The upkeep item shows the upkeep run's own status, although the list also holds a
		// newer run of one project's nightly work with another status.
		await expect(within(upkeepLabel.parentElement!).getByText('completed')).toBeInTheDocument();
		await expect(canvas.queryByText('Last nightly run')).not.toBeInTheDocument();
		await expect(within(upkeepLabel.parentElement!).queryByText('failed')).toBeNull();
		await expect(canvas.getByText('Last GC pass')).toBeInTheDocument();
		await expect(canvas.getAllByText('completed')).toHaveLength(1);
		const failedBadge = canvas.getByText('failed');
		await expect(canvas.getByText('Last session run').parentElement!).toContainElement(failedBadge);
		await userEvent.hover(failedBadge);
		const why = await screen.findByText('mike stopped before it finished', {
			selector: '[data-slot="tooltip-text"]'
		});
		await waitFor(() => expect(why).toBeVisible());
		await userEvent.unhover(failedBadge);
		const gcBadge = canvas.getByText('partial');
		const gcCell = canvas.getByText('Last GC pass').parentElement!;
		await expect(gcCell).toContainElement(gcBadge);
		for (const badge of [canvas.getByText('completed'), failedBadge, gcBadge]) {
			await expect(Math.abs(emptyWidthBeside(badge))).toBeLessThan(1);
		}
		// The cells reach from one inner edge of the strip to the other.
		const strip = canvas.getByLabelText('Consolidation run status');
		const cells = [...strip.children].map((cell) => cell.getBoundingClientRect());
		const inner = innerEdges(strip);
		await expect(Math.abs(Math.min(...cells.map((cell) => cell.left)) - inner.left)).toBeLessThan(
			1
		);
		await expect(Math.abs(Math.max(...cells.map((cell) => cell.right)) - inner.right)).toBeLessThan(
			1
		);
		const nextNightlyCell = canvas.getByText('Next nightly (expected)').parentElement!;
		await expect(
			within(nextNightlyCell).getByText(formatClockAbsolute(NEXT_NIGHTLY_AT))
		).toBeInTheDocument();
	}}
>
	{#snippet template(args)}
		<div style="max-width: 900px; padding: 12px;">
			<RunsStrip {...args} />
		</div>
	{/snippet}
</Story>
