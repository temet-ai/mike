<script lang="ts">
	import { CircleCheck, CircleDashed, CircleDot, CircleX } from '@lucide/svelte';
	import type { Fit } from '$lib/api/decisions';
	import { StatusMark, type StatusMarkTone } from '$lib/components/ui/status-mark';
	import { fitResult, resultOf, type FitResult } from '$lib/decisions/progress';

	/** What came of a fit. Only a model that can be used and is still the chosen one is green. */
	interface Props {
		fit: Pick<Fit, 'decision' | 'unusable'>;
		/** What became of its model since, or that it answers nothing yet: "later replaced". */
		note?: string | null;
		/** The note on a line of its own. */
		under?: boolean;
	}

	const { fit, note = null, under = false }: Props = $props();

	const LOOK: Record<FitResult, { icon: typeof CircleCheck; tone: StatusMarkTone }> = {
		chosen: { icon: CircleCheck, tone: 'success' },
		candidate: { icon: CircleDot, tone: 'strong' },
		not_chosen: { icon: CircleX, tone: 'quiet' },
		preview: { icon: CircleDashed, tone: 'quiet' }
	};
	const result = $derived(resultOf(fit));
	const look = $derived(LOOK[result]);
</script>

<StatusMark
	class={fit.unusable || (note !== null && !under)
		? 'items-start! leading-[18px]! [&>span:first-child]:mt-[3px]!'
		: undefined}
	icon={look.icon}
	tone={result === 'chosen' && note !== null ? 'quiet' : look.tone}
	label="{fitResult(fit)}{note === null || under ? '' : `, ${note}`}"
/>
{#if note !== null && under}<p class="note">{note}</p>{/if}

<style>
	.note {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-xs);
		line-height: 16px;
	}
</style>
