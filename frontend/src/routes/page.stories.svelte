<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { userEvent, within, expect, waitFor } from 'storybook/test';
	import HomePageHarness from './HomePageHarness.svelte';

	const { Story } = defineMeta({
		title: 'Routes/Home',
		component: HomePageHarness,
		tags: ['autodocs'],
		parameters: {
			layout: 'fullscreen',
			docs: {
				description: {
					component:
						'Home (/) — a live Pulse strip, a compact band of live sessions, and destination-card groups named as in the sidebar (Overview/Levers/Insight/System), one linked card per page with a figure.'
				}
			}
		}
	});
</script>

<Story
	name="Populated"
	tags={['data-driven', 'interactive']}
	args={{ scenario: 'populated' }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);

		await expect(canvas.getByRole('heading', { name: 'Home' })).toBeInTheDocument();
		await expect(canvas.getByText('ONLINE')).toBeInTheDocument();
		await expect(canvas.getByText('4d 02h')).toBeInTheDocument();

		await expect(canvas.getByRole('heading', { name: 'Sessions' })).toBeInTheDocument();
		await expect(canvas.getAllByText('Implement auth middleware').length).toBeGreaterThan(0);
		await expect(canvas.getAllByText('Refactor DB migrations').length).toBeGreaterThan(0);
		await expect(canvas.queryByText('Old finished session')).toBeNull();

		for (const name of ['Overview', 'Levers', 'Insight', 'System'])
			await expect(canvas.getByRole('heading', { name })).toBeInTheDocument();

		// Names and groups come from the sidebar; each card is one link, with no "Open".
		const cards = Array.from(
			canvasElement.querySelectorAll<HTMLElement>('[data-slot="destination-card"]')
		);
		await expect(cards).toHaveLength(9);
		await expect(canvas.queryAllByRole('link', { name: /^open/i })).toHaveLength(0);
		const mains = cards.map((c) => c.querySelector<HTMLAnchorElement>('a.dc-main')!);
		await expect(mains.map((a) => a.getAttribute('href')).sort()).toEqual(
			[
				'/agents',
				'/filter/workbench',
				'/projects',
				'/prompts',
				'/proposals',
				'/sessions',
				'/skills',
				'/steerers',
				'/tools'
			].sort()
		);
		for (const card of cards)
			for (const how of card.querySelectorAll('.dc-how'))
				await expect(how.closest('a.dc-main')).toBeNull();
		await expect(canvas.getByText('Steerers')).toBeInTheDocument();
		await expect(canvas.queryByText('Steering Monitor')).toBeNull();
		await expect(canvas.queryByText('Fleet')).toBeNull();

		await expect(document.body.querySelector('[data-slot="tour-popover"]')).toBeNull();
		await userEvent.click(canvas.getByRole('button', { name: /take a tour/i }));
		const tour = (await waitFor(() => {
			const d = document.body.querySelector('[data-slot="tour-popover"]');
			if (!d) throw new Error('tour did not open');
			return d as HTMLElement;
		})) as HTMLElement;
		await expect(tour).toHaveAttribute('role', 'dialog');
		await expect(within(tour).getByText('The live pulse')).toBeInTheDocument();
		await expect(within(tour).getByText('Step 1 of 6')).toBeInTheDocument();
		await waitFor(() => {
			const ring = document.body.querySelector('[data-slot="tour-spotlight"]');
			const pulse = canvasElement.querySelector('[data-slot="pulse-strip"]');
			if (!ring || !pulse) throw new Error('spotlight or pulse strip missing');
			const r = ring.getBoundingClientRect();
			const p = pulse.getBoundingClientRect();
			if (r.left > p.left || r.top > p.top || r.right < p.right || r.bottom < p.bottom)
				throw new Error('spotlight does not cover the pulse strip');
		});
		await userEvent.keyboard('{ArrowRight}');
		await waitFor(() => within(tour).getByText('Sessions running now'));
		await userEvent.keyboard('{Escape}');
		await waitFor(() => {
			if (document.body.querySelector('[data-slot="tour-popover"]'))
				throw new Error('tour still open after Escape');
		});
	}}
>
	{#snippet template(args)}
		<div class="h-[900px] w-[1100px] overflow-hidden bg-[var(--surface-bg)]">
			<HomePageHarness {...args} />
		</div>
	{/snippet}
</Story>
