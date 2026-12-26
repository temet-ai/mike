<!--
@component
Two times on one scale: the solid part runs to the median, the pale part to the 95% time. Bars that
are compared share one `max`. It is hidden from assistive technology, so print both figures beside it.
-->
<script lang="ts">
	import type { HTMLAttributes } from 'svelte/elements';
	import { cn } from '$lib/utils';

	type TimeBarProps = Omit<HTMLAttributes<HTMLSpanElement>, 'class' | 'children'> & {
		ref?: HTMLSpanElement | null;
		class?: string;
		p50: number | null;
		p95: number | null;
		max: number;
	};

	let {
		ref = $bindable(null),
		class: className,
		p50,
		p95,
		max,
		...restProps
	}: TimeBarProps = $props();

	const widthOf = (value: number | null) =>
		value === null || !(max > 0) ? 0 : Math.min(100, (Math.max(0, value) / max) * 100);
</script>

<span
	bind:this={ref}
	class={cn('tbar', className)}
	data-slot="time-bar"
	aria-hidden="true"
	{...restProps}
>
	<span class="tbar__p95" data-slot="time-bar-p95" style:width="{widthOf(p95)}%"></span>
	<span class="tbar__p50" data-slot="time-bar-p50" style:width="{widthOf(p50)}%"></span>
</span>

<style>
	.tbar {
		position: relative;
		display: block;
		min-width: 0;
		height: 8px;
		background: var(--surface-2);
	}
	.tbar > span {
		position: absolute;
		inset-block: 0;
		inset-inline-start: 0;
	}
	.tbar__p95 {
		background: var(--funk-blue-border);
	}
	.tbar__p50 {
		background: var(--signal-info);
	}
</style>
