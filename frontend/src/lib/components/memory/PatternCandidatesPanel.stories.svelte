<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import PatternCandidatesPanel from './PatternCandidatesPanel.svelte';
	import { stubFetchJsonRouter, typed, type TypedBody } from '$lib/test-support/storyFetchStubs';
	import type { CandidateEntry, CandidatesResponse } from '$lib/api/semantic';
	import type { PatternCandidateNamedDto } from '$lib/types';

	let status = 'open';
	let sendFirstAnswer = (): void => {};

	const CANDIDATE: CandidateEntry = {
		candidate: {
			id: 7,
			status: 'open',
			window_start: '2026-09-01T00:00:00Z',
			window_end: '2026-10-01T00:00:00Z',
			member_item_ids: [11, 12, 13, 14],
			member_count: 4,
			session_count: 3,
			medoid_item_id: 12,
			created_at: '2026-10-01T00:00:00Z',
			decided_at: null,
			decision_note: null,
			named_pattern: null
		},
		members: [
			{ item_id: 11, text: 'you asked me twice and I still ran the wrong suite' },
			{ item_id: 12, text: 'run the real suite, not the one you edited' },
			{ item_id: 13, text: 'that is the old test file again' },
			{ item_id: 14, status: 'gone' }
		]
	};

	// Two pages: the named one first, then eleven that stay open.
	const CANDIDATES: CandidateEntry[] = [
		CANDIDATE,
		...Array.from({ length: 11 }, (_, i) => ({
			candidate: {
				...CANDIDATE.candidate,
				id: 20 + i,
				member_item_ids: [100 + i],
				member_count: 1,
				session_count: 1,
				medoid_item_id: 100 + i
			},
			members: [{ item_id: 100 + i, text: `another correction, ${i + 1}` }]
		}))
	];

	function router(method: string, url: string): TypedBody {
		if (method === 'POST' && url.includes('/name')) {
			status = 'named';
			return typed<PatternCandidateNamedDto>({
				candidate_id: 7,
				status: 'named',
				sort_order: 1,
				anchor_ids: []
			});
		}
		if (url.includes('/api/semantic/patterns/candidates')) {
			const search = new URL(url, 'http://localhost').searchParams;
			const offset = Number(search.get('offset'));
			const limit = Number(search.get('limit'));
			const open = status === 'open' ? CANDIDATES : [];
			return typed<CandidatesResponse>({
				candidates: open.slice(offset, offset + limit),
				total: open.length,
				limit,
				offset
			});
		}
		return typed<Record<string, never>>({});
	}

	const { Story } = defineMeta({
		title: 'Memory/PatternCandidatesPanel',
		component: PatternCandidatesPanel,
		tags: ['autodocs']
	});
</script>

<Story
	name="PatternCandidatesPanel"
	loaders={[
		async () => {
			status = 'open';
			stubFetchJsonRouter(router);
			const answer = globalThis.fetch;
			const held = new Promise<void>((resolve) => (sendFirstAnswer = resolve));
			globalThis.fetch = async (...request) => {
				await held;
				return answer(...request);
			};
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.queryByText('No open candidates.')).toBeNull();
		await expect(canvas.getByText('Loading possible patterns…')).toBeVisible();
		sendFirstAnswer();
		await waitFor(() =>
			expect(canvas.getByText(/4 corrections in 3 sessions/)).toBeInTheDocument()
		);
		const shown = () => canvasElement.querySelectorAll('[data-candidate-id]').length;
		await expect(canvas.getByRole('heading', { level: 2 })).toHaveTextContent(
			'Possible new failure patterns · 12'
		);
		await expect(shown()).toBe(10);
		await userEvent.click(canvas.getByRole('button', { name: /^next page/i }));
		await expect(await canvas.findByText('another correction, 11')).toBeInTheDocument();
		await expect(shown()).toBe(2);
		await userEvent.click(canvas.getByRole('button', { name: /^previous page/i }));
		await expect(
			await canvas.findByText('run the real suite, not the one you edited')
		).toBeInTheDocument();

		const first = within(canvasElement.querySelector<HTMLElement>('[data-candidate-id="7"]')!);
		const buttons = [...first.getAllByRole('button')];
		await expect(buttons.map((button) => button.textContent?.trim())).toEqual([
			'Every member',
			'Name',
			'Dismiss'
		]);
		for (const button of buttons) {
			await expect(button).toHaveAttribute('data-slot', 'button');
		}
		for (const input of first.getAllByRole('textbox')) {
			await expect(input.closest('[data-slot="field"]')).not.toBeNull();
		}
		await userEvent.click(first.getByRole('button', { name: 'Every member' }));
		await expect(first.getByText('item 14 is gone')).toBeInTheDocument();
		await userEvent.click(first.getByRole('button', { name: 'Name' }));
		await expect(first.getByRole('alert')).toHaveTextContent(/3 to 64 lowercase/);
		await userEvent.type(first.getByLabelText('Pattern name for candidate 7'), 'ran-wrong-suite');
		await userEvent.type(
			first.getByLabelText('Description for candidate 7'),
			'Ran a different test suite than the gate runs.'
		);
		await userEvent.click(first.getByRole('button', { name: 'Name' }));
		await waitFor(() => expect(canvas.getByText('No open candidates.')).toBeInTheDocument());
	}}
/>
