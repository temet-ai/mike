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
						'Who started a session and what for, in the session page header. An issue opens on GitHub, a fleet run on the fleet page and an asker on its own session page.'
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
	name="Started for an issue"
	tags={['data-driven']}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const origin = canvasElement.querySelector('[data-slot="session-origin"]');
		await expect(origin?.textContent?.replace(/\s+/g, ' ').trim()).toBe(
			'Started by temet-work · mike#629 review (reviewer)'
		);
		await expect(canvas.getByRole('link', { name: 'mike#629' })).toHaveAttribute(
			'href',
			'https://github.com/temet-ai/mike/issues/629'
		);
	}}
/>
