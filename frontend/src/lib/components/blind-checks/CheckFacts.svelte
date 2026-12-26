<script lang="ts">
	import type { BlindCheck } from '$lib/api/blindChecks';
	import Part from '$lib/components/decisions/Part.svelte';
	import Terms from '$lib/components/decisions/Terms.svelte';
	import FactBlocks from './FactBlocks.svelte';

	/** Everything mike had in front of it, after the names of what is not there. */
	interface Props {
		check: Pick<BlindCheck, 'facts' | 'missing' | 'cut'>;
	}

	const { check }: Props = $props();

	const gaps = $derived(
		[
			{ name: 'Partly taken out', facts: check.cut },
			{ name: 'Empty', facts: check.missing }
		].filter((gap) => gap.facts.length > 0)
	);
</script>

<Part
	title="Facts given"
	help="What mike had in front of it for this question. Secrets and raw commands are taken out."
>
	{#if gaps.length > 0}
		<div class="gaps">
			<Terms>
				{#each gaps as gap (gap.name)}
					<dt>{gap.name}</dt>
					<dd>{gap.facts.join(', ')}</dd>
				{/each}
			</Terms>
		</div>
	{/if}
	{#if Object.keys(check.facts).length > 0}
		<FactBlocks facts={check.facts} />
	{:else}
		<p class="quiet">No facts were given.</p>
	{/if}
</Part>

<style>
	.gaps {
		margin-bottom: var(--space-4);
	}
	.quiet {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
