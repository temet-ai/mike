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
			launchedFor: { issue: 'temet-ai/mike#629', stage: 'review', role: 'reviewer' }
		}
	});
</script>

<Story
	name="Who started each session"
	tags={['data-driven']}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const lines = [...canvasElement.querySelectorAll('[data-slot="session-origin"]')].map((line) =>
			line.textContent?.replace(/\s+/g, ' ').trim()
		);
		await expect(lines).toEqual([
			'Started by temet-work · mike#629 review (reviewer)',
			'Started by a mike fleet · run models-2026 seat code-1',
			'Started by a mike job · wright engineer run 123'
		]);
		await expect(canvas.getByRole('link', { name: 'mike#629' })).toHaveAttribute(
			'href',
			'https://github.com/temet-ai/mike/issues/629'
		);
		await expect(
			canvas.getByRole('link', { name: 'run models-2026' }).getAttribute('href')
		).toContain('/fleet?');
		await expect(canvas.queryByRole('link', { name: 'run 123' })).toBeNull();
	}}
>
	{#snippet template(args)}
		<div class="flex flex-col gap-2">
			<SessionOrigin {...args} />
			<SessionOrigin
				{...args}
				launcher="mike_fleet"
				launchedFor={{ run_id: 'models-2026', seat: 'code-1' }}
			/>
			<SessionOrigin
				{...args}
				launcher="mike_job"
				launchedFor={{ job: 'wright_engineer', run_id: '123' }}
			/>
		</div>
	{/snippet}
</Story>
