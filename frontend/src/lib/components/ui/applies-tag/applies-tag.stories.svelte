<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect } from 'storybook/test';
	import AppliesTag from './applies-tag.svelte';

	const { Story } = defineMeta({
		title: 'UI/AppliesTag',
		component: AppliesTag,
		tags: ['autodocs']
	});
</script>

<Story
	name="On restart"
	play={async ({ canvasElement }) => {
		const tag = canvasElement.querySelector('[data-slot="applies-tag"]');
		await expect(tag?.textContent?.trim()).toBe('On restart');
		await expect(getComputedStyle(tag as Element).fontFamily).toContain('JetBrains Mono');
	}}
>
	<AppliesTag>On restart</AppliesTag>
</Story>
