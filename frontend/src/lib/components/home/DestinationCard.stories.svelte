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
		tag: 'Steerers',
		stat: { value: '4', label: 'enrolled' },
		href: '/steerers',
		howItWorksHref: '/help/guides/steering-concepts'
	}}
	play={async ({ canvasElement, args }) => {
		const canvas = within(canvasElement);

		await expect(canvas.getByText(args.tag, { exact: false })).toBeInTheDocument();
		await expect(canvas.getByText('4')).toBeInTheDocument();
		await expect(canvas.getByText('enrolled', { exact: false })).toBeInTheDocument();

		const card = canvas.getByRole('link', { name: /^steerers 4 enrolled$/i });
		await expect(card).toHaveAttribute('href', '/steerers');
		await expect(canvas.queryByText(/^open$/i)).toBeNull();
		const howLink = canvas.getByRole('link', { name: /how steerers works/i });
		await expect(howLink).toHaveAttribute('href', '/help/guides/steering-concepts');
		await expect(card.contains(howLink)).toBe(false);
	}}
>
	{#snippet template(args)}
		<div class="w-[320px]">
			<DestinationCard {...args} />
		</div>
	{/snippet}
</Story>
