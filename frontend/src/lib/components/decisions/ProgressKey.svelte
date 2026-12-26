<script lang="ts">
	import type { BarKind } from '$lib/decisions/progress';

	/** The swatch of a bar over time, for its legend and its hover text. */
	interface Props {
		kind: 'before' | BarKind;
	}

	const { kind }: Props = $props();
</script>

<span class="key" data-slot="progress-key" data-bar={kind}></span>

<style>
	.key {
		flex: none;
		width: 10px;
		height: 10px;
		background: var(--border-strong);
	}
	.key[data-bar='chosen'] {
		background: var(--data-teal-fg);
	}
	.key[data-bar='past'] {
		border: 1px solid var(--data-teal-fg);
		background: color-mix(in oklab, var(--data-teal-fg) 40%, var(--surface-card));
	}
	.key[data-bar='not_chosen'] {
		border: 2px solid var(--data-teal-fg);
		background: var(--data-teal-bg);
	}
	.key[data-bar='few'] {
		border: 1px dashed var(--text-3);
		background: transparent;
	}
	.key[data-bar='none'] {
		border: 1px solid var(--text-3);
		background: repeating-linear-gradient(135deg, var(--border-strong) 0 2px, transparent 2px 4px);
	}
</style>
