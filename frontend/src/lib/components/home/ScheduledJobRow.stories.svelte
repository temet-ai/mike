<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn } from 'storybook/test';
	import {
		NOW_DAY,
		TIME_ZONE,
		THIS_MACHINE,
		workerStatusJobs
	} from '../__fixtures__/scheduledJobs';
	import ScheduledJobRow from './ScheduledJobRow.svelte';

	const JOBS = workerStatusJobs();

	/**
	 * What the worker marks say, in fixture order: the role statuses, then the worker ones. A healthy
	 * worker (role running or quiet on schedule, worker running or idle) shows no mark.
	 */
	const WORDS = [
		'worker off',
		'stopped',
		'machine down',
		'nobody holds it',
		'lease expired',
		'waiting for quota',
		'not admitted',
		'retired',
		'older build',
		'not started: no checkout',
		'worker off',
		'not started'
	];

	const { Story } = defineMeta({
		title: 'Home/ScheduledJobRow',
		component: ScheduledJobRow,
		tags: ['autodocs']
	});
</script>

<Story
	name="Worker statuses"
	play={async ({ canvasElement }) => {
		const marks = [
			...canvasElement.querySelectorAll<HTMLElement>('[data-slot="scheduled-job-worker"]')
		];
		await expect(marks.map((mark) => mark.textContent?.trim())).toEqual(WORDS);
		// Every status cell keeps the same reserved width, with a mark or without one.
		const cells = [...canvasElement.querySelectorAll<HTMLElement>('.sj-status')];
		await expect(cells).toHaveLength(JOBS.length);
		const widths = cells.map((cell) => cell.getBoundingClientRect().width);
		for (const width of widths) await expect(width).toBeCloseTo(widths[0]!, 0);
		for (const mark of marks) {
			await expect(mark.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
		}
		const declined = canvasElement.querySelector(
			'[data-slot="scheduled-job-worker"][data-status="declined"]'
		);
		await expect(declined).toHaveAttribute('data-tone', 'info');
		const down = canvasElement.querySelector(
			'[data-slot="scheduled-job-worker"][data-status="holder_down"]'
		);
		await expect(down).toHaveAttribute('data-tone', 'danger');
	}}
>
	{#snippet template()}
		<ul class="m-0 w-[720px] list-none p-0">
			{#each JOBS as job (job.id)}
				<ScheduledJobRow
					{job}
					machineUuid={THIS_MACHINE}
					now={NOW_DAY}
					timeZone={TIME_ZONE}
					open={false}
					onToggle={fn()}
					onRun={fn()}
					onSetEnabled={fn()}
				/>
			{/each}
		</ul>
	{/snippet}
</Story>
