<script lang="ts">
	import type { HTMLAttributes } from 'svelte/elements';
	import type { Snippet } from 'svelte';
	import { cn } from '$lib/utils';

	type AppliesTagProps = Omit<HTMLAttributes<HTMLSpanElement>, 'class' | 'children'> & {
		class?: string;
		children?: Snippet;
	};

	let { class: className, children, ...restProps }: AppliesTagProps = $props();
</script>

<!-- When a change takes effect ("On restart", "Per session"): one plain-text style wherever it is shown. -->
<span
	data-slot="applies-tag"
	class={cn(
		'font-(family-name:--font-mono) text-[max(12px,var(--text-floor,0px))] font-normal normal-case tracking-normal text-(--text-3)',
		className
	)}
	{...restProps}
>
	{@render children?.()}
</span>
