<!--
@component
A bar that holds the place of a line or a number that is still loading, with the one motion that
may repeat (`data-motion="wait"`). It is hidden from assistive technology: whoever draws it says in
words what is loading. The size comes from `class` or `style`.
-->
<script lang="ts">
	import type { HTMLAttributes } from 'svelte/elements';
	import { cn } from '$lib/utils';

	const { class: className, ...restProps }: HTMLAttributes<HTMLSpanElement> = $props();
</script>

<span
	class={cn('skeleton block h-3 w-full', className)}
	data-slot="skeleton"
	data-motion="wait"
	aria-hidden="true"
	{...restProps}
></span>

<style>
	.skeleton {
		background: linear-gradient(
			90deg,
			var(--surface-3) 0%,
			var(--border-default) 50%,
			var(--surface-3) 100%
		);
		background-size: 200% 100%;
	}
</style>
