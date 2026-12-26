<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect } from 'storybook/test';
	import ProgressKey from './ProgressKey.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/ProgressKey',
		component: ProgressKey,
		tags: ['autodocs']
	});
	const KINDS = ['before', 'chosen', 'past', 'not_chosen', 'few', 'none'] as const;
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const looks = [...canvasElement.querySelectorAll('[data-slot="progress-key"]')].map((key) => {
			const { backgroundColor, backgroundImage, borderStyle, borderWidth } = getComputedStyle(key);
			return [backgroundColor, backgroundImage, borderStyle, borderWidth].join(' ');
		});
		await expect(new Set(looks).size).toBe(KINDS.length);
	}}
>
	{#snippet template()}
		<ul
			class="m-0 flex list-none gap-4 bg-[var(--surface-card)] p-4 text-[length:var(--text-xs)] text-[var(--text-2)]"
		>
			{#each KINDS as kind (kind)}
				<li class="flex items-center gap-1.5"><ProgressKey {kind} />{kind}</li>
			{/each}
		</ul>
	{/snippet}
</Story>
