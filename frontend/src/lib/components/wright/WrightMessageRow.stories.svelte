<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import { messageFixture, messages } from '../__fixtures__/wright';
	import WrightMessageRow from './WrightMessageRow.svelte';

	const { Story } = defineMeta({
		title: 'Wright/WrightMessageRow',
		component: WrightMessageRow,
		tags: ['autodocs']
	});

	const onUndoSteer = fn();
	const ROWS = messages();
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByText('You', { selector: '.msg__sender' })).toHaveLength(2);
		await expect(canvas.getByRole('link', { name: /Problem 703/ })).toHaveAttribute(
			'href',
			'#problem-703'
		);
		await expect(canvas.getByText('The mail itself stays queued.')).toBeVisible();
		await userEvent.click(canvas.getByRole('button', { name: /^Undo: Paused/ }));
		await expect(onUndoSteer).toHaveBeenCalledWith(ROWS[3]);
	}}
>
	{#snippet template()}
		<ol
			style="list-style: none; margin: 0; padding: 0 16px; max-inline-size: 44rem; background: var(--surface-card);"
		>
			{#each ROWS as message (message.id)}
				<WrightMessageRow {message} undo={{}} {onUndoSteer} />
			{/each}
		</ol>
	{/snippet}
</Story>

<Story
	name="Markdown body"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const title = canvas.getByRole('link', { name: 'Cause: find_text was sent the wrong name.' });
		await expect(title).toHaveAttribute('href', '#cause-18');
		await expect(title.closest('strong')).not.toBeNull();
		await expect(title.closest('p')).toHaveTextContent(/wrong name\. needle is what it takes\.$/);
		// A reply that links no problem has nothing to open: its title stays bold text.
		await expect(canvas.getByText('Cause: the callers sent the wrong name.').tagName).toBe(
			'STRONG'
		);
		await expect(canvasElement.textContent).not.toContain('**');
	}}
>
	{#snippet template()}
		<ol
			style="list-style: none; margin: 0; padding: 0 16px; max-inline-size: 44rem; background: var(--surface-card);"
		>
			<WrightMessageRow
				message={messageFixture({
					author: 'wright',
					body: 'I read the three failures.\n\n**Cause: `find_text` was sent the wrong name.** `needle` is what it takes.\n\n- request 765231 sent `query`',
					links: [{ kind: 'problem', id: 703 }]
				})}
				undo={{}}
				causeRowId={(problemId) => (problemId === 703 ? 'cause-18' : `problem-${problemId}`)}
				{onUndoSteer}
			/>
			<WrightMessageRow
				message={messageFixture({
					id: 2,
					author: 'wright',
					body: '**Cause: the callers sent the wrong name.** `find_text` renames it.'
				})}
				undo={{}}
				{onUndoSteer}
			/>
		</ol>
	{/snippet}
</Story>
