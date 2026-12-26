<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { tick } from 'svelte';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import { page } from '$app/state';
	import {
		BlindWorld,
		KEY,
		refusal,
		SESSION
	} from '$lib/components/blind-checks/__fixtures__/blindChecks';
	import Page from './+page.svelte';

	const { Story } = defineMeta({
		title: 'Routes/Blind checks',
		component: Page,
		tags: ['autodocs'],
		parameters: { layout: 'fullscreen' }
	});

	let world = new BlindWorld();
	/** Counts up to draw the page anew, as a reload does. */
	let visit = $state(0);
	const at = (search: string) =>
		void Object.assign(page, { url: new URL(`http://localhost/decisions/check${search}`) });
</script>

<Story
	name="Default"
	loaders={[
		async () => {
			world = new BlindWorld();
			at('');
			globalThis.fetch = world.fetch;
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const draw = () => canvas.getByRole('button', { name: 'Draw a check' });
		const tidy = () => canvas.findByRole('radio', { name: /tidy the export script/ });
		const point = () => canvas.getByRole('combobox', { name: 'Point' });
		const reload = async (search: string) => {
			at(search);
			visit += 1;
			await tick();
			await waitFor(() => expect(canvas.queryByText('Loading sessions')).toBeNull());
		};

		// Nothing is chosen for the reader among several sessions.
		await expect(await tidy()).not.toBeChecked();
		await waitFor(() => expect(point()).toBeEnabled());
		await expect(draw()).toBeDisabled();
		await expect(await canvas.findByRole('link', { name: 'Blind check 14' })).toHaveAttribute(
			'href',
			`/decisions/check/${KEY}`
		);

		// A reload brings both choices back.
		await reload(`?point=prod_detect&session=${SESSION}`);
		await waitFor(() => expect(draw()).toBeEnabled());
		await expect(await tidy()).toBeChecked();
		await expect(point()).toHaveValue('prod_detect');

		// A refused draw says why and keeps them.
		world.draw = refusal(404, 'No decision of "Prod detection" is left to check.');
		await userEvent.click(draw());
		await expect(
			await canvas.findByText(
				'No check was drawn: No decision of "Prod detection" is left to check.'
			)
		).toBeVisible();
		await expect(await tidy()).toBeChecked();
		await expect(point()).toHaveValue('prod_detect');
		await userEvent.selectOptions(point(), 'turn_judge');
		await expect(canvas.queryByText(/No check was drawn/)).toBeNull();

		// No session and no open check.
		world.sessions = { body: { sessions: [] } };
		world.open = { body: { checks: [] } };
		await reload('');
		await expect(await canvas.findByText('No session can take a check now')).toBeVisible();
		await expect(canvas.queryByRole('heading', { name: 'Open checks' })).toBeNull();
		world.sessions = new BlindWorld().sessions;
		await userEvent.click(canvas.getByRole('button', { name: 'Look again' }));
		await expect(await tidy()).toBeInTheDocument();

		// A mike without the routes.
		world.sessions = refusal(404);
		await reload('');
		await expect(await canvas.findByText('This mike has no blind checks')).toBeVisible();

		world = new BlindWorld();
		globalThis.fetch = world.fetch;
		await reload(`?point=prod_detect&session=${SESSION}`);
		await waitFor(() => expect(draw()).toBeEnabled());
	}}
>
	{#snippet template()}
		{#key visit}<Page />{/key}
	{/snippet}
</Story>
