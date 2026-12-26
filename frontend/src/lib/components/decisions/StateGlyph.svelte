<script lang="ts" module>
	import { CircleCheck, CircleDashed, CircleOff, Ruler } from '@lucide/svelte';
	import type { PointState } from '$lib/api/decisions';

	export const STATE_LOOK: Record<PointState, { icon: typeof Ruler; color: string }> = {
		learned: { icon: CircleCheck, color: 'var(--status-success-fg)' },
		rule: { icon: Ruler, color: 'var(--text-1)' },
		unresolved: { icon: CircleDashed, color: 'var(--text-3)' },
		inactive: { icon: CircleOff, color: 'var(--text-3)' }
	};
</script>

<script lang="ts">
	import { stateWord } from '$lib/decisions/words';

	interface Props {
		state: PointState;
		/** The word for screen readers. Left out where it already stands beside the glyph. */
		silent?: boolean;
	}

	const { state, silent = false }: Props = $props();

	const look = $derived(STATE_LOOK[state] ?? STATE_LOOK.unresolved);
	const Icon = $derived(look.icon);
</script>

<span class="glyph" data-slot="state-glyph" data-state={state} style:color={look.color}>
	<Icon size={13} aria-hidden="true" />
	{#if !silent}<span class="sr-only">{stateWord(state)}</span>{/if}
</span>

<style>
	.glyph {
		display: inline-flex;
		flex: none;
		width: 13px;
		height: 13px;
	}
</style>
