<!--
The room of a part of "What the judge did" while it loads, and its own height once it has arrived,
which is then the room of the next visit.
-->
<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import { Button } from '$lib/components/ui/button';
	import PartRoom from './PartRoom.svelte';
	import PartPlaceholder from './PartPlaceholder.svelte';
	import { keepRoom, roomFor } from './partRoom';

	const { Story } = defineMeta({
		title: 'Improvement/PartRoom',
		component: PartRoom,
		tags: ['autodocs']
	});
</script>

<script lang="ts">
	let arrived = $state(false);
</script>

<Story
	name="Default"
	loaders={[
		async () => {
			keepRoom('trend', 2, 240);
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const room = canvasElement.querySelector<HTMLElement>('[data-part="trend"]')!;
		const frame = room.querySelector<HTMLElement>('.edge')!;
		await expect(room.offsetHeight).toBe(240);
		await expect(frame.offsetHeight).toBe(240);
		await expect(canvas.getByRole('status')).toHaveTextContent('Loading the trend…');

		await userEvent.click(canvas.getByRole('button', { name: 'Let it arrive' }));
		await expect(canvas.queryByRole('status')).not.toBeInTheDocument();
		await expect(room.offsetHeight).toBeLessThan(240);
		await waitFor(() => expect(roomFor('trend', 2)).toBe(room.getBoundingClientRect().height));
	}}
>
	{#snippet template()}
		<div class="flex w-96 flex-col items-start gap-3 bg-[var(--surface-bg)] p-4">
			<Button variant="outline" size="sm" onclick={() => (arrived = true)}>Let it arrive</Button>
			<div class="w-full">
				<PartRoom part="trend" columns={2} {arrived} failed={false}>
					<section class="edge mech-group">
						<div class="band-body">
							{#if arrived}
								<p class="py-3 text-sm">22 to 28 September: 25% of turns labelled Corrected.</p>
							{:else}
								<PartPlaceholder label="Loading the trend…" />
							{/if}
						</div>
					</section>
				</PartRoom>
			</div>
		</div>
	{/snippet}
</Story>
