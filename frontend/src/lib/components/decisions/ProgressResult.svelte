<script lang="ts">
	import { CircleCheck, CircleDashed, CircleDot, CircleX } from '@lucide/svelte';
	import type { Fit } from '$lib/api/decisions';
	import { StatusMark, type StatusMarkTone } from '$lib/components/ui/status-mark';
	import { fitResult, resultOf, type FitResult } from '$lib/decisions/progress';

	/** What came of a fit. Only a chosen model that can be used is green. */
	interface Props {
		fit: Pick<Fit, 'decision' | 'unusable'>;
		/** What became of its model since: "later replaced". */
		later?: string | null;
	}

	const { fit, later = null }: Props = $props();

	const LOOK: Record<FitResult, { icon: typeof CircleCheck; tone: StatusMarkTone }> = {
		chosen: { icon: CircleCheck, tone: 'success' },
		candidate: { icon: CircleDot, tone: 'strong' },
		not_chosen: { icon: CircleX, tone: 'quiet' },
		preview: { icon: CircleDashed, tone: 'quiet' }
	};
	const look = $derived(LOOK[resultOf(fit)]);
</script>

<StatusMark
	class={fit.unusable ? 'items-start! leading-[18px]! [&>span:first-child]:mt-[3px]!' : undefined}
	icon={look.icon}
	tone={look.tone}
	label="{fitResult(fit)}{later === null ? '' : `, ${later}`}"
/>
