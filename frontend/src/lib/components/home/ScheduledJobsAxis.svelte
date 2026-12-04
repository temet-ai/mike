<script lang="ts">
	import { AXIS_TICKS_WIDE, axisLabels, zoneName } from './jobClock';

	interface Props {
		now: number;
		timeZone: string;
	}

	const { now, timeZone }: Props = $props();

	const labels = $derived(axisLabels(now, timeZone, AXIS_TICKS_WIDE));

	function tickClass(i: number): string {
		return i === 0
			? 'sj-tick sj-tick--first'
			: i === labels.length - 1
				? 'sj-tick sj-tick--last'
				: 'sj-tick';
	}
</script>

<div class="sj-axis" data-slot="scheduled-jobs-axis">
	<div class="sj-legend" data-slot="scheduled-jobs-legend">{zoneName(timeZone, now)}</div>
	<div class="sj-labels">
		<div class="sj-label-row">
			{#each labels as label, i (i)}
				<span
					class={tickClass(i)}
					data-odd={i % 2 === 1 ? '' : undefined}
					data-slot="axis-label"
					style="left: {label.percent}%"
				>
					{label.label}
				</span>
			{/each}
		</div>
	</div>
</div>

<style>
	.sj-axis {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		padding-block: var(--space-1);
		font-family: var(--font-mono);
		font-size: var(--text-caption);
		font-variant-numeric: tabular-nums;
		line-height: 14px;
	}
	.sj-legend {
		display: flex;
		gap: var(--space-2);
		color: var(--text-2);
	}
	.sj-labels {
		display: flex;
		flex-direction: column;
	}
	.sj-label-row {
		position: relative;
		height: 14px;
		color: var(--text-2);
	}
	.sj-tick {
		position: absolute;
		top: 0;
		transform: translateX(-50%);
	}
	.sj-tick--first {
		transform: none;
	}
	.sj-tick--last {
		transform: translateX(-100%);
	}
	@container (max-width: 40rem) {
		.sj-tick[data-odd] {
			display: none;
		}
	}

	@container (min-width: 64rem) {
		.sj-axis {
			grid-column: 1 / -1;
			display: grid;
			grid-template-columns: subgrid;
			align-items: start;
			gap: 0 var(--space-3);
		}
		.sj-legend {
			grid-column: 1 / 3;
			justify-self: end;
			text-align: right;
		}
		.sj-labels {
			grid-column: 3;
		}
	}
</style>
