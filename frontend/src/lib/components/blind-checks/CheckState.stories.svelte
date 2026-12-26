<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, waitFor, within } from 'storybook/test';
	import type { BlindState } from '$lib/api/blindChecks';
	import { recordHref } from '$lib/decisions/links';
	import type { LoadFailure } from '$lib/decisions/loaded.svelte';
	import { minutesAgo, RECORD_ID, TAKEN_BACK_WHYS, UNKNOWN_WHYS } from './__fixtures__/blindChecks';
	import CheckState from './CheckState.svelte';
	import { checksHref } from './links';

	const { Story } = defineMeta({
		title: 'Blind checks/CheckState',
		component: CheckState,
		tags: ['autodocs']
	});
	const at = minutesAgo(1);
	let now = $state.raw<BlindState | null>(null);
	let failure = $state.raw<LoadFailure | null>(null);
	const failed = (message: string, status: number) => ({ message, status, retired: false });

	const NOTHING = 'mike learns nothing from this check.';
	const TWICE = `You typed two different answers. Neither counts, and ${NOTHING}`;
	const SHOWN = "mike's answer was shown on the Decisions page, or the session read this check.";
	const UNKNOWN: Record<string, string> = {
		not_an_answer: 'The word after the colon is not one of the answers.',
		more_than_the_answer: 'The message held more than the reply.',
		pasted: 'The line was pasted. Type it by hand.',
		before_the_page_opened: 'The reply came before this page first showed the facts.',
		not_independent: `${SHOWN} This check can no longer count.`,
		author_unknown: 'mike could not tell that you typed the reply.',
		answered_twice: TWICE,
		a_new_reason: 'mike could not count the reply.'
	};
	const TAKEN: Record<string, string> = {
		answered_twice: TWICE,
		not_independent: `${SHOWN} ${NOTHING}`,
		author_unknown: 'mike can no longer tell that you typed the reply.',
		not_the_same_reply: 'The message with your reply has changed since.',
		left_out: 'The decision is now left out of what mike learns from.',
		pasted: 'The reply turned out to be pasted.'
	};
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const box = canvas.getByRole('status');
		const show = async (state: BlindState | null, text: string, buttons: string[]) => {
			now = state;
			await waitFor(() => expect(box).toHaveTextContent(text));
			await expect(canvas.queryAllByRole('link').map((link) => link.textContent?.trim())).toEqual(
				buttons
			);
			await expect(box.getBoundingClientRect().height).toBe(height);
		};
		failure = null;
		const { height } = box.getBoundingClientRect();
		await show(null, 'Loading the state', []);
		await show(
			{ state: 'waiting' },
			'mike sees your reply a few seconds after Claude has answered it.',
			[]
		);
		for (const why of [...UNKNOWN_WHYS, 'a_new_reason']) {
			const over = ['not_independent', 'answered_twice'].includes(why);
			await show(
				{ state: 'unknown', why, at },
				UNKNOWN[why] ?? 'no words',
				over ? ['Draw another'] : []
			);
			if (why.includes('_')) await expect(box).not.toHaveTextContent(why);
		}
		for (const why of [...TAKEN_BACK_WHYS, 'a_new_reason']) {
			const text = TAKEN[why] ?? `The reply no longer counts as an answer. ${NOTHING}`;
			await show({ state: 'taken_back', why, at }, text, ['Draw another']);
			if (why.includes('_')) await expect(box).not.toHaveTextContent(why);
		}
		await show({ state: 'closed' }, 'Replies no longer count.', ['Draw another']);
		failure = failed('mike does not answer.', 0);
		await show({ state: 'waiting' }, 'The page asks again every 5 seconds.', []);
		failure = failed('the database is away', 503);
		await show({ state: 'waiting' }, 'Cannot read the state', []);
		await expect(box).toHaveTextContent('the database is away');
		failure = null;
		await show(
			{ state: 'stored', answer: 'yes', at, record_id: RECORD_ID },
			'Until you open it, a different reply cancels yours. After that, a new reply changes nothing.',
			['Open decision', 'Draw another']
		);
		await expect(box).toHaveTextContent('Stored: yes');
	}}
>
	{#snippet template()}
		<div class="w-[480px] bg-[var(--surface-card)]">
			<CheckState
				state={now}
				closesAt={minutesAgo(-2880)}
				{failure}
				decisionHref={now?.state === 'stored' ? recordHref('prod_detect', RECORD_ID) : null}
				anotherHref={checksHref()}
			/>
		</div>
	{/snippet}
</Story>
