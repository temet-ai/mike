<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import ProposalRow from './ProposalRow.svelte';
	import {
		PROPOSAL_AGENT,
		PROPOSAL_EXISTING_RULE,
		PROPOSAL_NEW_RULE
	} from '$lib/test-support/proposalsFixtures';
	import type { DeclineReason, Proposal, ProposalDecision } from '$lib/api/proposals';

	const onDecide = fn();

	const PROPOSAL_WITH_CODE: Proposal = {
		...PROPOSAL_NEW_RULE,
		lesson_id: 1324,
		text: 'Run `cargo fmt --check` on the final tree before a push, and `cargo deny check` after a dependency changes.',
		topic: 'checks before a push',
		reason:
			'The skill reviewer placed this lesson in a rule: `cargo fmt --check` holds for every push.',
		user_prompt: `ci fails on \`cargo fmt --check\` again, run it before you push\n\n${'The log says the same on every run.\n'.repeat(30)}`
	};

	const REFUSED = 'mike is on its fallback database, so nothing was stored.';

	const box = (el: Element): DOMRect => el.getBoundingClientRect();

	const { Story } = defineMeta({
		title: 'Proposals/ProposalRow',
		component: ProposalRow,
		tags: ['autodocs']
	});
</script>

<script lang="ts">
	let decision = $state<ProposalDecision | null>(null);
	let declinedFor = $state<DeclineReason | null>(null);
	let error = $state<string | null>(null);

	/** Refuses the first answer and takes every later one. */
	let refusedOnce = false;
	function answer(next: 'accept' | 'decline' | 'clear', reason?: DeclineReason): void {
		error = refusedOnce ? null : REFUSED;
		if (refusedOnce) {
			decision = next === 'clear' ? null : next === 'accept' ? 'accepted' : 'declined';
			declinedFor = reason ?? null;
		}
		refusedOnce = true;
	}
</script>

<Story
	name="Rule and agent proposals"
	play={async ({ canvasElement }) => {
		onDecide.mockClear();
		const canvas = within(canvasElement);
		const fresh = within(canvas.getByTestId('new-rule'));
		await expect(fresh.getByText('Waiting on you')).toBeInTheDocument();
		await expect(fresh.getByText('.claude/rules/dependency-pins.md')).toBeInTheDocument();
		await expect(fresh.getByText(/^Creates/)).toBeInTheDocument();
		await expect(fresh.getByText(/# Dependency pins/)).toBeInTheDocument();
		const shortPrompt = fresh.getByText(
			'no, put the tag pin back, the release build cannot see your local path'
		);
		await expect(shortPrompt).toBeInTheDocument();
		await expect(shortPrompt).not.toHaveAttribute('tabindex');
		await expect(getComputedStyle(shortPrompt).maskImage).toBe('none');
		await expect(fresh.getByRole('button', { name: 'Undo decision' })).toHaveAttribute(
			'aria-disabled',
			'true'
		);
		await userEvent.click(fresh.getByRole('button', { name: 'Accept' }));
		await expect(onDecide).toHaveBeenCalledWith('accept');

		const reasons = within(fresh.getByRole('group', { name: 'Decline, because it is' }));
		await expect(reasons.getAllByRole('button').map((b) => b.textContent?.trim())).toEqual([
			'already said elsewhere',
			'not for this file',
			'badly worded',
			'not worth having'
		]);

		const accepted = within(canvas.getByTestId('existing-rule'));
		await expect(accepted.getByText('.claude/rules/frontend-copy.md')).toBeInTheDocument();
		await expect(accepted.getByText(/^Adds to/)).toBeInTheDocument();
		await expect(accepted.getByRole('button', { name: 'Accept' })).toHaveAttribute(
			'aria-disabled',
			'true'
		);
		await expect(
			accepted.queryByRole('group', { name: 'Decline, because it is' })
		).not.toBeInTheDocument();
		await expect(
			accepted.getByText(/add the text above to \.claude\/rules\/frontend-copy\.md yourself/)
		).toBeInTheDocument();

		const agent = within(canvas.getByTestId('agent'));
		await expect(agent.getByText('.claude/agents/release-reviewer.md')).toBeInTheDocument();

		// A refusal, a reason and the outcome all stand in the room held for them.
		const answered = canvas.getByTestId('answered');
		const row = within(answered);
		const height = box(answered).height;
		await userEvent.click(row.getByRole('button', { name: 'badly worded' }));
		await expect(row.getByRole('alert')).toHaveTextContent(REFUSED);
		await expect(row.getByRole('button', { name: /^badly worded\s?, chosen$/ })).toHaveFocus();
		await expect(box(answered).height).toBe(height);
		await userEvent.click(row.getByRole('button', { name: 'not worth having' }));
		await expect(
			row.getByText(/^Declined because it is not worth having\. It stays a lesson/)
		).toBeInTheDocument();
		await expect(row.getByRole('button', { name: 'Decline' })).toHaveFocus();
		await expect(box(answered).height).toBe(height);
		await userEvent.click(row.getByRole('button', { name: 'Undo decision' }));
		await expect(row.getByRole('button', { name: 'badly worded' })).toBeInTheDocument();
		await expect(box(answered).height).toBe(height);

		const coded = canvas.getByTestId('with-code');
		const lesson = coded.querySelector<HTMLElement>('[data-slot="proposal-text"]')!;
		await expect([...lesson.querySelectorAll('code')].map((c) => c.textContent)).toEqual([
			'cargo fmt --check',
			'cargo deny check'
		]);
		await expect(lesson).toHaveTextContent(PROPOSAL_WITH_CODE.text.replaceAll('`', ''));
		await expect(
			within(coded).getByText('cargo fmt --check', { selector: 'dd code' })
		).toBeVisible();
		const said = within(coded).getByText(/ci fails on/);
		await expect(said.textContent).toBe(PROPOSAL_WITH_CODE.user_prompt);
		await expect(said.scrollHeight).toBeGreaterThan(said.clientHeight);
		await expect(box(said).height).toBeLessThan(200);
		await expect(said.tabIndex).toBe(0);
		await expect(getComputedStyle(said).maskImage).toContain('linear-gradient');
		// The change is the text of the file itself, so its backticks stay.
		await expect(coded.querySelector('pre')).toHaveTextContent('- Run `cargo fmt --check` on');
	}}
>
	{#snippet template()}
		<div class="flex w-[52rem] flex-col gap-3 bg-[var(--surface-bg)] p-4">
			<div data-testid="new-rule"><ProposalRow proposal={PROPOSAL_NEW_RULE} {onDecide} /></div>
			<div data-testid="existing-rule">
				<ProposalRow proposal={PROPOSAL_EXISTING_RULE} {onDecide} />
			</div>
			<div data-testid="agent"><ProposalRow proposal={PROPOSAL_AGENT} {onDecide} /></div>
			<div data-testid="answered">
				<ProposalRow
					proposal={{ ...PROPOSAL_AGENT, lesson_id: 1331, decision }}
					{declinedFor}
					{error}
					onDecide={answer}
				/>
			</div>
			<div data-testid="with-code"><ProposalRow proposal={PROPOSAL_WITH_CODE} {onDecide} /></div>
		</div>
	{/snippet}
</Story>
