<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { tick } from 'svelte';
	import { expect, waitFor, within } from 'storybook/test';
	import { page } from '$app/state';
	import {
		BlindWorld,
		closed,
		KEY,
		LEAKS,
		minutesAgo,
		RECORD_ID,
		stored,
		TAKEN_BACK_WHYS,
		takenBack,
		unknown,
		UNKNOWN_WHYS,
		waiting,
		type StateFixture
	} from '$lib/components/blind-checks/__fixtures__/blindChecks';
	import Page from './+page.svelte';

	const { Story } = defineMeta({
		title: 'Routes/Blind check',
		component: Page,
		tags: ['autodocs'],
		parameters: { layout: 'fullscreen' }
	});

	let world = new BlindWorld();
	/** Counts up to draw the page anew, as a reload does. */
	let visit = $state(0);
	let visibility: DocumentVisibilityState = 'hidden';
	const see = (state: DocumentVisibilityState) => {
		visibility = state;
		document.dispatchEvent(new Event('visibilitychange'));
	};
</script>

<Story
	name="Default"
	loaders={[
		async () => {
			world = new BlindWorld();
			visibility = 'hidden';
			Object.defineProperty(document, 'visibilityState', {
				configurable: true,
				get: () => visibility
			});
			Object.assign(page, {
				url: new URL(`http://localhost/decisions/check/${KEY}`),
				params: { key: KEY }
			});
			globalThis.fetch = world.fetch;
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const box = () => canvasElement.querySelector<HTMLElement>('[data-slot="check-state"]');

		// A page nobody sees does not start the clock.
		await expect(canvas.getByText('Loading the check')).toBeInTheDocument();
		await expect(world.calls).toEqual([]);
		see('visible');
		await expect(await canvas.findByText('go on then')).toBeVisible();
		await waitFor(() => expect(box()).toHaveTextContent('Waiting for your reply'));
		await expect(world.count('POST', '/open')).toBe(1);

		// Every state repaints its own part and moves nothing above it.
		const places = () =>
			['[data-slot="check-question"] p', '.line__say', '[data-fact]'].map(
				(part) => canvasElement.querySelector(part)?.getBoundingClientRect().top
			);
		const before = places();
		const become = async (state: StateFixture, title: string) => {
			world.state = { body: { ...state, ...LEAKS } };
			see('visible');
			await waitFor(() => expect(document.title).toBe(title));
			await waitFor(() => expect(box()).not.toHaveTextContent('Waiting for your reply'));
			await expect(box()).not.toHaveTextContent(/[a-z]_[a-z]/);
			await expect(places()).toEqual(before);
		};
		for (const why of [...UNKNOWN_WHYS, 'a_new_reason'])
			await become(unknown(why), 'Not stored — Blind check 14 — mike');

		// A second wrong reply shows, though it is wrong for the same reason.
		await become(unknown('pasted', minutesAgo(9)), 'Not stored — Blind check 14 — mike');
		await waitFor(() => expect(box()).toHaveTextContent('The line was pasted.'));
		const first = box()?.textContent;
		await become(unknown('pasted', minutesAgo(8)), 'Not stored — Blind check 14 — mike');
		await waitFor(() => expect(box()?.textContent).not.toBe(first));

		await expect(canvasElement.innerHTML).not.toContain(String(RECORD_ID));
		await become(stored(), 'Stored — Blind check 14 — mike');
		await expect(canvas.getByRole('link', { name: 'Open decision' })).toHaveAttribute(
			'href',
			`/decisions/prod_detect/${RECORD_ID}`
		);
		// A second, different reply cancels the stored one.
		await become(takenBack('answered_twice'), 'Taken back — Blind check 14 — mike');
		await expect(canvas.queryByRole('link', { name: 'Open decision' })).toBeNull();
		for (const why of [...TAKEN_BACK_WHYS, 'a_new_reason'])
			await become(takenBack(why), 'Taken back — Blind check 14 — mike');
		await become(closed(), 'Closed — Blind check 14 — mike');

		// A reload gives the same page.
		visit += 1;
		await tick();
		await waitFor(() => expect(box()).toHaveTextContent('Closed'));
		await waitFor(() => expect(places()).toEqual(before));

		world.state = { body: waiting() };
		see('visible');
		await waitFor(() => expect(box()).toHaveTextContent('Waiting for your reply'));
	}}
>
	{#snippet template()}
		{#key visit}<Page />{/key}
	{/snippet}
</Story>
