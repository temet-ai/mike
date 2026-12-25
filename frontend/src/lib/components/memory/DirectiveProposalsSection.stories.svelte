<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import DirectiveProposalsSection from './DirectiveProposalsSection.svelte';
	import {
		stubFetchError,
		stubFetchJsonRouter,
		typed,
		type TypedBody
	} from '$lib/test-support/storyFetchStubs';
	import { DIRECTIVES_PER_PAGE } from './listPages';
	import type { DirectiveProposal, ProposalDetail } from '$lib/api/directiveProposals';
	import type { DirectiveProposalApprovedDto, DirectiveProposalRejectedDto } from '$lib/types';

	const PROPOSAL: DirectiveProposal = {
		id: 4,
		uuid: '00000000-0000-4000-8000-000000000004',
		source: 'repeated_directive',
		scope: 'project',
		project_id: 2,
		class: 'commit',
		polarity: 'allow',
		status: 'open',
		proposed_kind: 'preference',
		proposed_text: 'Just commit when the tests are green, stop asking me every time.',
		evidence_count: 3,
		session_count: 2,
		first_evidence_at: '2026-09-10T10:00:00Z',
		last_evidence_at: '2026-09-20T10:00:00Z',
		created_at: '2026-09-21T03:00:00Z',
		decided_at: null,
		decision_note: null
	};

	// Three pages, the last with one proposal.
	const PROPOSALS: DirectiveProposal[] = [
		PROPOSAL,
		...Array.from({ length: 2 * DIRECTIVES_PER_PAGE }, (_, i) => ({
			...PROPOSAL,
			id: 20 + i,
			uuid: `00000000-0000-4000-8000-${String(20 + i).padStart(12, '0')}`,
			proposed_text: `Push when the checks pass, proposal ${i + 1}.`
		}))
	];
	let open = PROPOSALS;

	function router(method: string, url: string): TypedBody {
		const decidedId = Number(url.match(/\/(\d+)\/(?:approve|reject)$/)?.[1]);
		if (method === 'POST' && url.includes('/approve')) {
			open = open.filter((proposal) => proposal.id !== decidedId);
			return typed<DirectiveProposalApprovedDto>({
				id: decidedId,
				status: 'approved',
				lessons: []
			});
		}
		if (method === 'POST' && url.includes('/reject')) {
			open = open.filter((proposal) => proposal.id !== decidedId);
			return typed<DirectiveProposalRejectedDto>({ id: decidedId, status: 'rejected' });
		}
		if (url.match(/\/api\/directive-proposals\/4$/)) {
			return typed<ProposalDetail>({
				proposal: PROPOSAL,
				evidence: [
					{
						kind: 'dossier_entry',
						ref_id: 11,
						operator_turn_id: 90,
						session_id: 1,
						observed_at: PROPOSAL.first_evidence_at,
						detail: {},
						message_text: 'just commit it',
						gone: false
					},
					{
						kind: 'dossier_entry',
						ref_id: 12,
						operator_turn_id: null,
						session_id: 2,
						observed_at: PROPOSAL.last_evidence_at,
						detail: {},
						message_text: null,
						gone: true
					}
				]
			});
		}
		if (url.includes('/api/directive-proposals')) {
			return typed<{
				proposals: DirectiveProposal[];
				next_cursor: number | null;
				suggested_accept?: Record<string, number>;
			}>({
				proposals: open,
				next_cursor: null,
				...(url.includes('sort=suggested') ? { suggested_accept: { '4': 0.7 } } : {})
			});
		}
		return typed<Record<string, never>>({});
	}

	/** The distance from the top of the window at which an element's first text is drawn. */
	function firstLineOf(el: Element): number {
		const texts = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
		while (texts.nextNode()) {
			if (!texts.currentNode.textContent?.trim()) continue;
			const line = document.createRange();
			line.selectNodeContents(texts.currentNode);
			return line.getBoundingClientRect().top;
		}
		throw new Error('the element has no text');
	}

	const { Story } = defineMeta({
		title: 'Memory/DirectiveProposalsSection',
		component: DirectiveProposalsSection,
		tags: ['autodocs']
	});
</script>

<Story
	name="DirectiveProposalsSection"
	loaders={[
		async () => {
			open = PROPOSALS;
			stubFetchJsonRouter(router);
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() =>
			expect(canvasElement.querySelector('[data-proposal-id="4"]')).not.toBeNull()
		);
		await expect(canvasElement.querySelector('[data-proposal-text]')?.textContent).toBe(
			PROPOSAL.proposed_text
		);

		const heading = canvas.getByRole('heading', { level: 2 });
		await expect(heading).toHaveTextContent('Proposed standing directives · 11');
		const header = heading.closest('header, .band-hd')!;
		await expect(
			firstLineOf(header.nextElementSibling!) - header.getBoundingClientRect().bottom
		).toBeGreaterThanOrEqual(12);
		for (const card of canvasElement.querySelectorAll('[data-proposal-id]')) {
			const lined = getComputedStyle(card).borderTopWidth === '0px' ? card.parentElement! : card;
			await expect(getComputedStyle(lined).borderTopWidth).not.toBe('0px');
			await expect(firstLineOf(card) - lined.getBoundingClientRect().top).toBeGreaterThanOrEqual(
				12
			);
		}

		const shownIds = () =>
			[...canvasElement.querySelectorAll('[data-proposal-id]')].map((card) =>
				Number(card.getAttribute('data-proposal-id'))
			);
		const next = canvas.getByRole('button', {
			name: 'Next page of Proposed standing directives'
		});
		const seen = shownIds();
		await expect(seen).toHaveLength(DIRECTIVES_PER_PAGE);
		await userEvent.click(next);
		seen.push(...shownIds());
		await userEvent.click(next);
		await expect(shownIds()).toHaveLength(1);
		seen.push(...shownIds());
		await expect(seen).toEqual(PROPOSALS.map((proposal) => proposal.id));

		// The last page empties, so the section goes to the page before it.
		await userEvent.click(canvas.getByRole('button', { name: 'Reject' }));
		await waitFor(() => expect(heading).toHaveTextContent('Proposed standing directives · 10'));
		await expect(shownIds()).toEqual(seen.filter((_, i) => i >= 5 && i < 10));

		await userEvent.click(
			canvas.getByRole('button', { name: 'Previous page of Proposed standing directives' })
		);
		await userEvent.click(canvas.getAllByRole('button', { name: 'Every piece of evidence' })[0]!);
		await waitFor(() =>
			expect(canvasElement.querySelector('[data-evidence-ref="12"]')?.textContent).toContain(
				'is gone'
			)
		);
		await expect(canvasElement.querySelector('[data-slot="accept-chance"]')).toBeNull();
		await userEvent.selectOptions(canvas.getByLabelText('Order'), 'suggested');
		await waitFor(() =>
			expect(
				canvasElement
					.querySelector('[data-slot="accept-chance"]')
					?.textContent?.replace(/\s+/g, ' ')
					.trim()
			).toBe('accept 70%')
		);

		open = [PROPOSAL];
		await userEvent.click(canvas.getAllByRole('button', { name: 'Reject' })[0]!);
		await waitFor(() => expect(canvas.getByText('No open proposals.')).toBeTruthy());
	}}
>
	{#snippet template()}
		<!-- As far from the top of the window as the app's top bar keeps it, where the heading sticks. -->
		<div class="bg-[var(--surface-bg)] px-4 pt-12 pb-4">
			<DirectiveProposalsSection />
		</div>
	{/snippet}
</Story>

<Story
	name="Loading again after a failure"
	loaders={[
		async () => {
			stubFetchError('mike is starting');
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const retry = await canvas.findByRole('button', { name: 'Retry' });
		let answer = () => {};
		globalThis.fetch = async () => {
			await new Promise<void>((resolve) => (answer = resolve));
			return Response.json({ proposals: [PROPOSAL], next_cursor: null });
		};
		await userEvent.click(retry);
		await expect(await canvas.findByText('Loading directives…')).toBeVisible();
		await expect(canvas.queryByRole('alert')).toBeNull();
		answer();
		await waitFor(() =>
			expect(canvasElement.querySelector('[data-proposal-id="4"]')).not.toBeNull()
		);
	}}
>
	{#snippet template()}
		<div class="bg-[var(--surface-bg)] p-4">
			<DirectiveProposalsSection />
		</div>
	{/snippet}
</Story>
