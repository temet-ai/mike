<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import SessionOrigin from './SessionOrigin.svelte';

	const { Story } = defineMeta({
		title: 'Components/Shell/SessionOrigin',
		component: SessionOrigin,
		tags: ['autodocs'],
		parameters: {
			layout: 'padded',
			docs: {
				description: {
					component:
						'Who started a session and what for, in the session page header. An issue opens on GitHub, a fleet run on the fleet page and an asker on its own session page; any other run is plain text.'
				}
			}
		},
		args: {
			sessionId: '683aa521-0000-4000-8000-000000000001',
			project: '/Users/dev/myproject',
			launcher: 'temet_work',
			launchedFor: { issue: 'temet-ai/mike#629', stage: 'review', role: 'reviewer' },
			lastSeen: hoursAgo(1)
		}
	});

	function hoursAgo(hours: number): string {
		return new Date(Date.now() - hours * 3_600_000).toISOString();
	}

	function originLine(canvasElement: HTMLElement): string | undefined {
		return canvasElement
			.querySelector('[data-slot="session-origin"]')
			?.textContent?.replace(/\s+/g, ' ')
			.trim();
	}
</script>

<Story
	name="Started for an issue"
	tags={['data-driven']}
	play={async ({ canvasElement }) => {
		await expect(originLine(canvasElement)).toBe(
			'· Started by temet-work · mike#629 review (reviewer)'
		);
		await expect(within(canvasElement).getByRole('link', { name: 'mike#629' })).toHaveAttribute(
			'href',
			'https://github.com/temet-ai/mike/issues/629'
		);
	}}
/>

<Story
	name="Asked through ask-kit"
	tags={['data-driven']}
	args={{
		launcher: 'ask_kit',
		launchedFor: { asker: '0a09ce94-0000-4000-8000-000000000002', kit: 'code' }
	}}
	play={async ({ canvasElement }) => {
		await expect(originLine(canvasElement)).toBe(
			'· Started by ask-kit · session 0a09ce94 through the code kit'
		);
		await expect(
			within(canvasElement).getByRole('link', { name: 'session 0a09ce94' }).getAttribute('href')
		).toContain('sessions/0a09ce94-0000-4000-8000-000000000002');
	}}
/>

<Story
	name="Mike job"
	tags={['data-driven']}
	args={{ launcher: 'mike_job', launchedFor: { job: 'wright_engineer', run_id: '123' } }}
	play={async ({ canvasElement }) => {
		await expect(originLine(canvasElement)).toBe(
			'· Started by a mike job · wright engineer run 123'
		);
		await expect(within(canvasElement).queryByRole('link')).toBeNull();
	}}
/>

<Story
	name="Fleet run"
	tags={['data-driven']}
	args={{
		launcher: 'mike_fleet',
		launchedFor: { run_id: 'models-2026', seat: 'code-1' },
		lastSeen: hoursAgo(100)
	}}
	play={async ({ canvasElement }) => {
		await expect(originLine(canvasElement)).toBe(
			'· Started by a mike fleet · run models-2026 seat code-1'
		);
		const link = within(canvasElement).getByRole('link', { name: 'run models-2026' });
		const href = new URL(link.getAttribute('href') ?? '', window.location.href);
		await expect(Object.fromEntries(href.searchParams)).toEqual({
			project: '/Users/dev/myproject',
			node: '683aa521-0000-4000-8000-000000000001',
			window: '168'
		});
	}}
/>

<Story
	name="Person"
	tags={['data-driven']}
	args={{ launcher: 'person', launchedFor: null }}
	play={async ({ canvasElement }) => {
		await expect(originLine(canvasElement)).toBeUndefined();
	}}
/>

<Story
	name="No launcher"
	tags={['data-driven']}
	args={{ launcher: null, launchedFor: null }}
	play={async ({ canvasElement }) => {
		await expect(originLine(canvasElement)).toBeUndefined();
	}}
/>
