<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect } from 'storybook/test';
	import { testKindWords, type TestKind } from '$lib/decisions/progress';
	import ProgressMarker from './ProgressMarker.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/ProgressMarker',
		component: ProgressMarker,
		tags: ['autodocs']
	});
	const KINDS: TestKind[] = ['whole', 'mixed', 'part', 'lessons', 'unknown'];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const shapes = [...canvasElement.querySelectorAll('[data-slot="progress-marker"]')].map(
			(marker) => [...marker.children].map((shape) => shape.tagName).join(' ')
		);
		await expect(shapes).toHaveLength(KINDS.length);
		await expect(new Set(shapes).size).toBe(3);
	}}
>
	{#snippet template()}
		<ul class="m-0 flex w-[420px] list-none flex-col gap-2 bg-[var(--surface-card)] p-4 text-sm">
			{#each KINDS as kind, i (kind)}
				<li class="flex items-center gap-2">
					<svg
						class="text-[var(--data-teal-fg)]"
						width="16"
						height="16"
						viewBox="-8 -8 16 16"
						aria-hidden="true"
					>
						<ProgressMarker {kind} x={0} y={0} marked={i === 4} />
					</svg>
					{testKindWords({ kind, whole: 40, part: 12 })}
				</li>
			{/each}
		</ul>
	{/snippet}
</Story>
