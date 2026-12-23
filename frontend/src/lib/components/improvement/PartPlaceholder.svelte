<!--
@component
What a part of "What the judge did" shows while its request has not answered: the words of what is
loading, and a few bars. It sits inside the part's own frame.
-->
<script lang="ts">
	import { Skeleton } from '$lib/components/ui/skeleton';

	interface Props {
		label: string;
	}

	const { label }: Props = $props();
</script>

<div class="pp" data-slot="part-placeholder">
	<div class="pp-words">
		<span
			class="h-4 w-4 shrink-0 rounded-full border-2 border-[var(--border-default)] border-t-[var(--text-2)]"
			data-motion="wait wait-spin"
			aria-hidden="true"
		></span>
		<p role="status">{label}</p>
	</div>
	<Skeleton class="w-3/4" />
	<Skeleton />
	<Skeleton class="w-1/2" />
</div>

<style>
	.pp {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.pp-words {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.pp-words p {
		margin: 0;
	}
</style>
