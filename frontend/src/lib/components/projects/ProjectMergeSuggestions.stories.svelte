<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import ProjectMergeSuggestions, { pairKey } from './ProjectMergeSuggestions.svelte';

	const REMOTE =
		'gitlab.example.com/northern-region/customer-platform/storefront-services/checkout-and-payments-api';

	const { Story } = defineMeta({
		title: 'Projects/ProjectMergeSuggestions',
		component: ProjectMergeSuggestions,
		tags: ['autodocs'],
		args: {
			suggestions: [
				{
					source_path: 'projects/temet/mike-old',
					target_uuid: 'uuid-mike',
					target_path: 'projects/temet/mike',
					probability: 1,
					because: 'Both have the remote github.com/temet-ai/mike'
				},
				{
					source_path: 'mobile/storefront/ios-app',
					target_uuid: 'uuid-android-app',
					target_path: 'mobile/storefront/android-app',
					probability: 0.82
				}
			],
			onMerge: fn(),
			onDifferent: fn()
		}
	});
</script>

<Story
	name="Two pairs"
	play={async ({ args, canvasElement }) => {
		const list = within(canvasElement);
		await userEvent.click(
			list.getByRole('button', {
				name: 'projects/temet/mike-old and projects/temet/mike are different projects'
			})
		);
		await expect(args.onDifferent).toHaveBeenCalledWith(args.suggestions[0]);
		await expect(args.onMerge).not.toHaveBeenCalled();
	}}
/>

<Story
	name="Choice not saved"
	args={{
		errors: new Map([
			[
				pairKey({
					source_path: 'projects/temet/mike-old',
					target_uuid: 'uuid-mike',
					target_path: '',
					probability: 1
				}),
				'mike did not answer'
			]
		])
	}}
	play={async ({ canvasElement }) => {
		const alert = within(canvasElement).getByRole('alert');
		await expect(alert).toHaveTextContent('The choice was not saved: mike did not answer');
		await expect(alert.closest('li')).toHaveTextContent('projects/temet/mike-old');
	}}
/>

<Story
	name="Long remote"
	args={{
		suggestions: [
			{
				source_path: 'clients/north/storefront/checkout-and-payments-api',
				target_uuid: 'uuid-checkout',
				target_path: 'clients/north/checkout-and-payments-api',
				probability: 1,
				because: `Both have the remote ${REMOTE}`
			},
			{
				source_path: 'projects/temet/mike/.claude/worktrees/wright-fixes-2026-11-26',
				target_uuid: 'uuid-mike',
				target_path: 'projects/temet/mike',
				probability: 1,
				because: 'One is a worktree folder of the other'
			}
		]
	}}
/>
