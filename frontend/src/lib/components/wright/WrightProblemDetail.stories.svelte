<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, within } from 'storybook/test';
	import { detailFixture, findingFixture, problemFixture } from '../__fixtures__/wright';
	import WrightProblemDetail from './WrightProblemDetail.svelte';

	const { Story } = defineMeta({
		title: 'Wright/WrightProblemDetail',
		component: WrightProblemDetail,
		tags: ['autodocs']
	});

	const onUndo = fn();

	/** A finding as the engineer writes one: code in backticks, and steps where there are several. */
	const detail = detailFixture();
	detail.findings.rows = [
		{
			...findingFixture(),
			symptom: '`work_thread_checkpoint` is called without a `tldr`',
			suspected_cause: 'The tool description does not say `tldr` is required.',
			confirmed_cause:
				'The schema marks `tldr` optional while `checkpoint()` rejects an empty one.\n\nThe caller reads the schema, so it never learns of the rule.',
			remedy:
				'1. Mark `tldr` required in `work_threads.rs`.\n2. Name the limit of `tldr` in the description.'
		},
		{
			...findingFixture(),
			id: 6,
			cause_established: false,
			confirmed_cause: null,
			suspected_cause:
				'It came after an earlier `needs `slug`` refusal. The check matched any tool named `mcp__%`.'
		}
	];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('Cause established')).toBeVisible();

		// The four texts of a finding show code as code, and every word and step of them is there.
		const finding = canvasElement.querySelector('#finding-5') as HTMLElement;
		await expect(finding.textContent).not.toContain('`');
		const code = [...finding.querySelectorAll('code')].map((el) => el.textContent);
		await expect(code).toEqual([
			'work_thread_checkpoint',
			'tldr',
			'tldr',
			'tldr',
			'checkpoint()',
			'tldr',
			'work_threads.rs',
			'tldr'
		]);
		const field = (name: string): string =>
			within(finding).getByText(name, { selector: 'dt' }).nextElementSibling?.textContent ?? '';
		await expect(within(finding).getByText(/is called without a/)).toHaveTextContent(
			'work_thread_checkpoint is called without a tldr'
		);
		await expect(field('Suspected')).toContain(
			'The tool description does not say tldr is required.'
		);
		await expect(field('Confirmed')).toContain('The caller reads the schema');
		await expect(field('Remedy')).toMatch(/1\..*Mark tldr required.*2\..*Name the limit/s);

		await expect(finding).toHaveTextContent('Code defect · owned by crates/mike-mcp/');

		// A quoted message with code of its own is one piece of code; the sentences after it are text.
		const quoting = canvasElement.querySelector('#finding-6') as HTMLElement;
		await expect([...quoting.querySelectorAll('code')].map((el) => el.textContent)).toEqual([
			'needs `slug`',
			'mcp__%'
		]);

		await expect(canvas.getByRole('list', { name: 'Repair 2 progress' })).toBeVisible();
		const repair = canvasElement.querySelector('#repair-2') as HTMLElement;
		await expect(repair.textContent).toContain('Landed · branch wright/repair-5 · ');
		// No dot between two facts, here or in another section, has lost a space.
		await expect(canvasElement.textContent).not.toMatch(/\S·|·\S/);
		await expect(canvas.getByRole('link', { name: /Commit afc42e23c4d1/ })).toHaveAttribute(
			'href',
			'https://github.com/temet-ai/mike/commit/afc42e23c4d1'
		);
		await expect(canvas.getByText(/Run 3: Finished/)).toBeVisible();
		await expect(
			canvas.getByRole('button', { name: /^Undo: Tell undelivered senders/ })
		).toBeEnabled();
	}}
>
	{#snippet template()}
		<div
			class="edge"
			style="padding: 16px; max-inline-size: 44rem; --edge-surface: var(--surface-card);"
		>
			<WrightProblemDetail
				problem={problemFixture()}
				{detail}
				undo={{}}
				{onUndo}
				onMore={() => {}}
				onRetry={() => {}}
			/>
		</div>
	{/snippet}
</Story>
