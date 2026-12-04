<script lang="ts">
	import type { OperatorTurnDto } from '$lib/types';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import Badge from '$lib/components/shared/Badge.svelte';
	import {
		verdictSource,
		sourceTip,
		reactionTip,
		deliveryTip,
		verdictHistoryHref
	} from './turnVerdictChips';

	let { turn }: { turn: OperatorTurnDto } = $props();

	const source = $derived(verdictSource(turn));
	// Only the sources that differ from the usual judged row get a chip of their own.
	const showSource = $derived(
		source === 'operator' || source === 'frustration close' || source === 'legacy'
	);
	const HISTORY_TIP = ' Opens the verdict history.';

	type Chip = {
		axis: 'reaction' | 'delivery' | 'source';
		text: string;
		tip: string;
		active: boolean;
	};

	const chips = $derived.by<Chip[]>(() => {
		const out: Chip[] = [];
		const judged = source === 'judge' ? ` ${sourceTip('judge')}` : '';
		if (turn.reaction) {
			out.push({
				axis: 'reaction',
				text: turn.reaction.replaceAll('_', ' '),
				tip: reactionTip(turn.reaction) + judged,
				active: false
			});
		}
		if (turn.delivery) {
			out.push({
				axis: 'delivery',
				text: turn.delivery.replaceAll('_', ' '),
				tip: deliveryTip(turn.delivery) + (turn.reaction ? '' : judged),
				active: false
			});
		}
		if (showSource) {
			out.push({
				axis: 'source',
				text: source,
				tip: sourceTip(source),
				active: source === 'operator'
			});
		}
		return out;
	});
</script>

<span class="inline-flex items-center gap-1" data-verdict-source={source}>
	{#each chips as chip, i (chip.axis)}
		{#if i === 0}
			<Tooltip text={chip.tip + HISTORY_TIP}>
				{#snippet child({ props })}
					<a
						{...props}
						class="group/vh inline-flex rounded-[2px] outline-none focus-visible:ring-1 focus-visible:ring-[var(--interactive-focus-ring)]"
						href={verdictHistoryHref(turn.turn_id)}
						target="_blank"
						rel="external noopener noreferrer"
					>
						<Badge
							variant={chip.active ? 'chip-active' : 'chip-muted'}
							class="group-hover/vh:border-[var(--interactive-active-border)] group-hover/vh:text-[var(--interactive-active-fg)]"
							data-verdict-axis={chip.axis}
						>
							{chip.text}
						</Badge>
					</a>
				{/snippet}
			</Tooltip>
		{:else}
			<Tooltip text={chip.tip}>
				<Badge variant={chip.active ? 'chip-active' : 'chip-muted'} data-verdict-axis={chip.axis}>
					{chip.text}
				</Badge>
			</Tooltip>
		{/if}
	{/each}
</span>
