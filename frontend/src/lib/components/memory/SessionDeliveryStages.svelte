<script lang="ts">
	import DeliveryRequestLink from '$lib/components/memory/DeliveryRequestLink.svelte';
	import TitleHint from '$lib/components/shared/TitleHint.svelte';
	import type { InjectionStage, SessionDelivery } from '$lib/api/sessionDelivery';

	interface Props {
		sessionId: string;
		data: SessionDelivery;
	}

	let { sessionId, data }: Props = $props();

	interface StageGroup {
		stage: string;
		reasons: { label: string; count: number; failed: boolean }[];
		total: number;
		firstRequestId: number;
	}

	// One row per stage; the reasons it gave sit inline on that row with their request counts.
	function group(stages: InjectionStage[]): StageGroup[] {
		const groups: StageGroup[] = [];
		for (const stage of stages) {
			let entry = groups.find((g) => g.stage === stage.stage);
			if (!entry) {
				entry = { stage: stage.stage, reasons: [], total: 0, firstRequestId: stage.first_request_id };
				groups.push(entry);
			}
			entry.reasons.push({
				label: reasonLabel(stage),
				count: stage.request_count,
				failed: stage.outcome === 'failed_closed'
			});
			entry.total += stage.request_count;
			entry.firstRequestId = Math.min(entry.firstRequestId, stage.first_request_id);
		}
		return groups.sort((a, b) => a.stage.localeCompare(b.stage));
	}

	const applied = $derived(group(data.injection_stages.filter((s) => s.outcome === 'applied')));
	const notApplied = $derived(group(data.injection_stages.filter((s) => s.outcome !== 'applied')));

	const GAPS_HINT = $derived(
		[
			...data.evidence_gaps.map((gap) => gap.detail),
			'Delivered means mike put the text into a request. It does not show that the model read it or followed it.'
		].join(' ')
	);

	function plural(n: number, word: string): string {
		return `${n} ${word}${n === 1 ? '' : 's'}`;
	}

	// The reason text without the stage's own name, so the row adds information.
	function reasonLabel(stage: InjectionStage): string {
		const reason = stage.reason_code.replaceAll('_', ' ');
		const stem = stage.stage.replaceAll('_', ' ').replace(/s$/, '');
		return reason.replace(new RegExp(`^${stem}(?:s|ed)?(?=\\s|$)\\s*`), '');
	}
</script>

{#snippet rows(groups: StageGroup[], outcome: string)}
	<ul class="sds-list" role="list">
		{#each groups as row (row.stage)}
			<li class="sds-row" data-slot="session-delivery-stage" data-outcome={outcome}>
				<span class="sds-name">{row.stage}</span>
				<span class="sds-dim sds-reasons">
					{#if row.reasons.length === 1 && !row.reasons[0]?.label}
						{plural(row.total, 'request')}
					{:else}
						{#each row.reasons as reason, index (index)}
							{#if index > 0}
								<span aria-hidden="true">·</span>
							{/if}
							<span class:sds-failed={reason.failed}>
								{reason.label || 'other'}
								{reason.count}
							</span>
						{/each}
					{/if}
				</span>
				{#if outcome === 'applied'}
					<span class="sds-dim">·</span>
					<DeliveryRequestLink
						{sessionId}
						requestId={row.firstRequestId}
						label={`#${row.firstRequestId}`}
					/>
				{/if}
			</li>
		{/each}
	</ul>
{/snippet}

<div class="sds" data-slot="session-delivery-stages">
	{#if applied.length > 0}
		<section class="sds-section" aria-label="Changes applied to requests">
			<h4 class="sds-heading">Applied to requests ({applied.length})</h4>
			{@render rows(applied, 'applied')}
		</section>
	{/if}

	{#if notApplied.length > 0}
		<section class="sds-section" aria-label="Stages that left requests unchanged">
			<h4 class="sds-heading">Left requests unchanged ({notApplied.length})</h4>
			{@render rows(notApplied, 'unchanged')}
		</section>
	{/if}

	<h4 class="sds-heading" data-slot="session-delivery-gaps">
		Not recorded
		<TitleHint text={GAPS_HINT} title="Not recorded" />
	</h4>
</div>

<style>
	.sds {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.sds-section {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.sds-heading {
		margin: 0;
		font-family: var(--font-mono, monospace);
		display: flex;
		align-items: center;
		gap: var(--space-2);
		font-size: var(--text-xs);
		font-weight: var(--weight-display);
		text-transform: uppercase;
		letter-spacing: var(--track-display);
		color: var(--text-2);
	}
	.sds-failed {
		color: var(--red-bright);
	}
	.sds-list {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.sds-row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		font-size: var(--text-sm);
	}
	.sds-name {
		font-family: var(--font-mono, monospace);
		color: var(--text-1);
	}
	.sds-reasons {
		display: inline-flex;
		flex-wrap: wrap;
		gap: var(--space-1);
	}
	.sds-dim {
		font-size: var(--text-xs);
		color: var(--text-3);
	}
</style>
