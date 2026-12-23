<!--
@component
What a part of "What the judge did" shows while its request has not answered: a few bars, and for
a screen reader the words of what is loading. It sits inside the part's own frame.
-->
<script lang="ts">
	import { Skeleton } from '$lib/components/ui/skeleton';

	interface Props {
		label: string;
	}

	const { label }: Props = $props();
</script>

<div class="pp" data-slot="part-placeholder">
	<p class="sr-only" role="status">{label}</p>
	<Skeleton class="w-3/4" />
	<Skeleton />
	<Skeleton class="w-1/2" />
</div>

<style>
	.pp {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding-block: var(--space-3);
	}
</style>
