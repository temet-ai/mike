<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import SteerVerdictControl from './SteerVerdictControl.svelte';
	import {
		stubFetchError,
		stubFetchJsonRouter,
		typed,
		type TypedBody
	} from '$lib/test-support/storyFetchStubs';
	import type { SteerEvaluationLabelDto } from '$lib/types';

	const NOT_KEPT = 'mike runs on its local fallback database. So nothing was stored.';
	let posted: string | null = null;

	function router(method: string, url: string): TypedBody {
		if (method === 'POST' && url.includes('/label')) {
			posted = url;
			return typed<SteerEvaluationLabelDto>({ label_id: 5 });
		}
		return typed<Record<string, never>>({});
	}

	const { Story } = defineMeta({
		title: 'Shell/SteerVerdictControl',
		component: SteerVerdictControl,
		tags: ['autodocs']
	});
</script>

<Story
	name="SteerVerdictControl"
	loaders={[
		async () => {
			posted = null;
			stubFetchError(NOT_KEPT);
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const note = canvas.getByRole('textbox', { name: 'Note on this steer' });
		await userEvent.type(note, 'came too late');
		await userEvent.click(canvas.getByRole('button', { name: 'Wrong' }));
		await expect(await canvas.findByRole('alert')).toHaveTextContent(`Not saved: ${NOT_KEPT}`);
		await expect(note).toHaveValue('came too late');
		await expect(canvas.getByRole('button', { name: 'Wrong' })).toHaveAttribute(
			'aria-pressed',
			'false'
		);
		stubFetchJsonRouter(router);
		await userEvent.click(canvas.getByRole('button', { name: 'Wrong' }));
		await waitFor(() =>
			expect(canvasElement.querySelector('[data-steer-verdict="wrong"]')).not.toBeNull()
		);
		await expect(posted).toContain(
			'/api/steering/evaluations/0b6f3c1e-0000-4000-8000-000000000001/label'
		);
		await expect(canvas.getByRole('button', { name: 'Wrong' })).toHaveAttribute(
			'aria-pressed',
			'true'
		);
	}}
>
	{#snippet template()}
		<div class="bg-[var(--surface-bg)] p-4">
			<SteerVerdictControl evaluationUuid="0b6f3c1e-0000-4000-8000-000000000001" />
		</div>
	{/snippet}
</Story>
