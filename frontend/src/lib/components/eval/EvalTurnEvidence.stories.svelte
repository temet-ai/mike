<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, waitFor, within } from 'storybook/test';
	import type { EvalReviewContextDto } from '$lib/api/evalRuns';
	import EvalTurnEvidence from './EvalTurnEvidence.svelte';
	import {
		DETAIL_10487,
		FACTS_10487,
		QUOTE_10487,
		SESSION_10487,
		context
	} from '$lib/test-support/evalReviewFixtures';

	const HREF = `/sessions/${SESSION_10487}?request=212616`;

	const { Story } = defineMeta({
		title: 'Eval/EvalTurnEvidence',
		component: EvalTurnEvidence,
		tags: ['autodocs'],
		args: {
			context: DETAIL_10487.context,
			facts: { status: 'ok', facts: FACTS_10487 },
			keyAxes: ['delivery'],
			cited: { key: 'reply', span: QUOTE_10487 },
			turnNumber: 1,
			nextTurnNumber: 2,
			turnHref: HREF,
			onRetryFacts: fn()
		}
	});

	let other = $state<EvalReviewContextDto | null>(null);
</script>

<Story
	name="Turn 10487"
	play={async ({ canvasElement }) => {
		const c = within(canvasElement);
		await expect(canvasElement.textContent).toContain('This turn · turn 1');
		const heads = [...canvasElement.querySelectorAll('figcaption')].map((f) =>
			f.textContent?.replace(/\s+/g, ' ').trim()
		);
		await expect(heads[0]).toMatch(/^You wrote, \d\d:\d\d$/);
		await expect(heads[1]).toMatch(/^Claude's last message, \d\d:\d\d$/);
		await expect(heads[2]).toMatch(
			/^You replied, \d\d:\d\d this became turn 2 · marked: the part the labelling quoted$/
		);
		await expect(c.getByTestId('operator-prompt').textContent).toBe(
			DETAIL_10487.context?.user_prompt
		);
		const factsRow = c.getByTestId('turn-facts').textContent?.replace(/\s+/g, ' ') ?? '';
		await expect(factsRow).toMatch(
			/What it did ran 22 min 212 tool calls, 5 returned an error [▸ ]*34 files read or edited still running when you replied/
		);
		await expect(factsRow).not.toContain('ended normally');
		await expect(c.getByTestId('assistant-text').closest('.edge-blue')).not.toBeNull();
		await expect(c.getByTestId('next-message').querySelector('mark')?.textContent).toBe(
			QUOTE_10487
		);
		await expect(c.getByTestId('next-message').closest('.edge-blue')).toBeNull();
		await expect(c.getAllByRole('link')).toHaveLength(1);
		await expect(c.getByTestId('turn-link').getAttribute('href')).toBe(HREF);
		await expect(canvasElement.textContent).not.toMatch(
			/characters|Everything the assistant wrote|answer key/
		);

		await userEvent.click(c.getByRole('button', { name: /34 files read or edited/ }));
		await expect(canvasElement.querySelectorAll('li')).toHaveLength(34);

		other = context(10487, {
			final_answer: null,
			missing_answer: 'still_working',
			last_words: 'Now I will run the tests.',
			reply_is_open: true
		});
		const said = await c.findByTestId('last-words');
		await expect(c.getByTestId('assistant-text')).toHaveTextContent(
			'Claude gave no final answer: the turn ended while it was still working.'
		);
		await expect(said).toHaveTextContent('Now I will run the tests.');
		await expect(c.getByTestId('reply-open')).toBeVisible();
		await expect(c.queryByTestId('running-words')).toBeNull();
		await expect(canvasElement.textContent).toContain(
			'What Claude last said while it was still working'
		);
		await expect(canvasElement.textContent).not.toContain("Claude's last message");
		other = context(10487, {
			is_left_out: true,
			reply_is_left_out: true,
			user_prompt: null,
			final_answer: null,
			next_genuine_text: null,
			prompt_state: 'left_out',
			assistant_state: 'left_out',
			next_message_state: 'left_out',
			missing_answer: 'cut_off'
		});
		await expect(await c.findByTestId('turn-left-out')).toHaveTextContent(
			'This turn is left out of what mike learns from, so its text is not shown.'
		);
		await expect(c.getByTestId('next-message')).toHaveTextContent(
			'Your reply belongs to a turn that is left out'
		);
		await expect(canvasElement.textContent).not.toMatch(/not captured|No record of/);
		other = null;
		await waitFor(() => expect(c.queryByTestId('reply-open')).toBeNull());
		await expect(await c.findByText(/^Claude's last message/)).toBeVisible();
	}}
>
	{#snippet template(args)}
		<div class="edge mech-group" style="--edge: var(--edge-sm); max-width: 60rem;">
			<EvalTurnEvidence {...args} context={other ?? args.context} />
		</div>
	{/snippet}
</Story>
