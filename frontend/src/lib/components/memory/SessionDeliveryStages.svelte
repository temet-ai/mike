<script lang="ts">
	import DeliveryRequestLink from '$lib/components/memory/DeliveryRequestLink.svelte';
	import { stageLabel } from '$lib/settings/stageLabel';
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
				entry = {
					stage: stage.stage,
					reasons: [],
					total: 0,
					firstRequestId: stage.first_request_id
				};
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
		return groups.sort((a, b) => stageLabel(a.stage).localeCompare(stageLabel(b.stage)));
	}

	const applied = $derived(group(data.injection_stages.filter((s) => s.outcome === 'applied')));
	const notApplied = $derived(group(data.injection_stages.filter((s) => s.outcome !== 'applied')));

	function plural(n: number, word: string): string {
		return `${n} ${word}${n === 1 ? '' : 's'}`;
	}

	// The reason without the words that name its stage, so the row adds information.
	function reasonLabel(stage: InjectionStage): string {
		const words = stage.reason_code.split('_');
		const stageWords = stage.stage.split('_').filter((w) => w.length >= 3);
		const names = (word: string) =>
			stageWords.some((w) => w.slice(0, 4) === word.slice(0, 4) && word.length >= 3);
		let cut = -1;
		words.slice(0, 3).forEach((word, i) => {
			if (names(word)) cut = i;
		});
		const rest = words.slice(cut + 1);
		// "added by mod" under "Lessons delivered by tether" says only what the stage name says.
		const named = stageLabel(stage.stage).toLowerCase().split(/\s+/);
		const filler = new Set(['added', 'delivered', 'by', 'the', 'mod']);
		return rest.every((w) => filler.has(w) || named.includes(w)) ? '' : rest.join(' ');
	}
</script>

{#snippet rows(groups: StageGroup[], outcome: string)}
	<ul class="sds-list" role="list">
		{#each groups as row (row.stage)}
			<li class="sds-row" data-slot="session-delivery-stage" data-outcome={outcome}>
				<span class="sds-name">{stageLabel(row.stage)}</span>
				{#if row.reasons.length === 1 && (outcome === 'applied' || !row.reasons[0]?.label)}
					<span class="sds-line">{plural(row.total, 'request')}</span>
				{:else}
					{#each row.reasons as reason, index (index)}
						<span class="sds-line" class:sds-failed={reason.failed}>
							{reason.label || 'other'}
							{reason.count}
						</span>
					{/each}
				{/if}
				{#if outcome === 'applied'}
					<span class="sds-line">
						<DeliveryRequestLink
							{sessionId}
							requestId={row.firstRequestId}
							label={`#${row.firstRequestId}`}
						/>
					</span>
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
		<section
			class="sds-section sds-section--unchanged"
			aria-label="Stages that left requests unchanged"
		>
			<h4 class="sds-heading">Left requests unchanged ({notApplied.length})</h4>
			{@render rows(notApplied, 'unchanged')}
		</section>
	{/if}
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
		column-count: 4;
		column-gap: var(--space-6);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.sds-row {
		display: flex;
		flex-direction: column;
		break-inside: avoid;
		margin-bottom: var(--space-2);
		font-size: var(--text-sm);
	}
	.sds-name {
		font-family: var(--font-mono, monospace);
		color: var(--text-1);
	}
	.sds-line {
		font-size: var(--text-xs);
		color: var(--text-3);
		overflow-wrap: anywhere;
	}
</style>
