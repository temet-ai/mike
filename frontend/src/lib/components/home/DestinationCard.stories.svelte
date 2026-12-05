<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import DestinationCard from './DestinationCard.svelte';

	const { Story } = defineMeta({
		title: 'Home/DestinationCard',
		component: DestinationCard,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	args={{
		group: 'levers',
		tag: 'Steering',
		stat: { value: '4', label: 'steerers enrolled' },
		openHref: '/steering',
		howItWorksHref: '/help/guides/steering-concepts'
	}}
	play={async ({ canvasElement, args }) => {
		const canvas = within(canvasElement);

		await expect(canvas.getByText(args.tag, { exact: false })).toBeInTheDocument();
		await expect(canvas.getByText('4')).toBeInTheDocument();
		await expect(canvas.getByText('steerers enrolled', { exact: false })).toBeInTheDocument();

		const openLink = canvas.getByRole('link', { name: /open/i });
		await expect(openLink).toHaveAttribute('href', '/steering');
		const howLink = canvas.getByRole('link', { name: /how steering works/i });
		await expect(howLink).toHaveAttribute('href', '/help/guides/steering-concepts');
	}}
>
	{#snippet template(args)}
		<div class="w-[320px]">
			<DestinationCard {...args} />
		</div>
	{/snippet}
</Story>
