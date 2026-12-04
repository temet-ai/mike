<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { within, expect, waitFor, userEvent } from 'storybook/test';
	import IncomingMailboxMessage from './IncomingMailboxMessage.svelte';
	import 'augmented-ui/augmented-ui.min.css';
	import type { MailboxMessage } from '$lib/api/mailbox';
	import type { DeliveryInfo } from './timelineTurnView';

	const SESSION_ID = 'sess-11111111-2222-3333-4444-555555555555';
	const SENDER_ID = 'sess-aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee';
	const STATIC_NOW = new Date('2026-07-02T15:00:00Z').getTime();

	const DELIVERED: MailboxMessage = {
		message_uuid: 'm-delivered-1',
		from_session_uuid: SENDER_ID,
		to_session_uuid: SESSION_ID,
		body:
			'Heads-up: the shared ledger helper moved to timelineTurnView.ts — rebase before you touch TurnCard.\n\n' +
			'Second line proves the full body is reachable after expand — never sliced.',
		queued_at: '2026-07-02T14:50:00Z',
		claimed_at: '2026-07-02T14:52:00Z',
		sent_request_id: 85102,
		sent_at: '2026-07-02T14:53:10Z',
		consumed_at: null,
		dead_lettered_at: null,
		delivery_attempts: 1,
		status: 'delivered'
	};

	const QUEUED: MailboxMessage = {
		message_uuid: 'm-queued-1',
		from_session_uuid: null,
		to_session_uuid: SESSION_ID,
		body: 'Reminder: run scripts/sb-test before you hand the timeline work back.',
		queued_at: '2026-07-02T14:59:00Z',
		claimed_at: null,
		sent_request_id: null,
		sent_at: null,
		consumed_at: null,
		dead_lettered_at: null,
		delivery_attempts: 0,
		status: 'pending'
	};

	const JOB_WHAT: Record<string, string> = {
		b3tr9opx0: 'Start the SPA dev server',
		b1mdfwbo1: 'Run the Storybook tests',
		b9kk2q7z1: 'Build the frontend'
	};
	const COPY_BODY = (job: string): string =>
		`[mike work registry] Background job ${job} (${JOB_WHAT[job]}) is still running.`;
	const COPIES: DeliveryInfo[] = [
		{
			job: 'b3tr9opx0',
			at: '2026-07-02T13:56:05Z',
			reply: 'Both servers are in use. Neither is hung.'
		},
		{ job: 'b1mdfwbo1', at: '2026-07-02T17:33:25Z', reply: '' }
	].map(({ job, at, reply }) => ({
		message: { ...DELIVERED, message_uuid: `m-${job}`, body: COPY_BODY(job) },
		bandId: job === 'b3tr9opx0' ? 2791 : 2816,
		firstRequest: job === 'b3tr9opx0' ? 2791 : 2816,
		lastRequest: job === 'b3tr9opx0' ? 2815 : 2833,
		at,
		wireText: COPY_BODY(job),
		reply
	}));

	const SAME_TIME_JOBS = ['b3tr9opx0', 'b1mdfwbo1', 'b9kk2q7z1'];
	const SAME_TIME: DeliveryInfo[] = SAME_TIME_JOBS.map((job) => ({
		message: { ...DELIVERED, message_uuid: `m-${job}`, body: COPY_BODY(job) },
		bandId: 4579,
		firstRequest: 4579,
		lastRequest: 4581,
		at: '2026-07-02T20:48:00Z',
		wireText: COPY_BODY(job),
		reply: ''
	}));
	const { Story } = defineMeta({
		title: 'Shell/IncomingMailboxMessage',
		component: IncomingMailboxMessage,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);

		await expect(canvas.getByText('Incoming message')).toBeInTheDocument();
		await expect(canvas.getByText('16:53 SAST, 2 Jul')).toBeInTheDocument();
		await expect(canvas.getByText('turn 02')).toBeInTheDocument();
		await expect(canvas.getByText(/Heads-up: the shared ledger helper moved/)).toBeInTheDocument();
		await expect(canvas.queryByText(/Second line proves/)).not.toBeInTheDocument();
		await expect(canvas.queryByText('click message to expand')).toBeNull();

		const deliveredToggle = canvas.getByRole('button', { name: /expand incoming message/i });
		await expect(deliveredToggle).toHaveAttribute('aria-expanded', 'false');
		await userEvent.click(deliveredToggle);
		await expect(deliveredToggle).toHaveAttribute('aria-expanded', 'true');

		await waitFor(() =>
			expect(canvas.getByText(/Second line proves the full body is reachable/)).toBeInTheDocument()
		);

		await expect(canvas.getByText('Queued message')).toBeInTheDocument();
		await expect(canvas.getByText('waiting for next turn')).toBeInTheDocument();
		await expect(canvas.getByText(/run scripts\/sb-test/)).toBeInTheDocument();

		const deliveredCard = canvasElement.querySelector('.im-card--delivered');
		const queuedCard = canvasElement.querySelector('.im-card--queued');
		for (const card of [deliveredCard, queuedCard]) {
			if (!card) continue;
			const style = getComputedStyle(card);
			await expect(style.borderLeftWidth).toBe(style.borderTopWidth);
			await expect(style.borderLeftWidth).toBe(style.borderRightWidth);
		}
	}}
>
	{#snippet template()}
		<div
			style="max-width: 640px; background: var(--surface-bg); padding: 16px; display: flex; flex-direction: column; gap: 8px;"
		>
			<IncomingMailboxMessage
				message={DELIVERED}
				variant="delivered"
				sessionId={SESSION_ID}
				now={STATIC_NOW}
				turnIndex={2}
				query=""
			/>
			<IncomingMailboxMessage
				message={QUEUED}
				variant="queued"
				sessionId={SESSION_ID}
				now={STATIC_NOW}
				turnIndex={null}
				query=""
			/>
		</div>
	{/snippet}
</Story>

<Story
	name="Repeated notice naming two jobs"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('2 notices · 2 jobs')).toBeInTheDocument();
		await expect(canvas.getByText(/15:56 to 19:33 SAST, 2 Jul/)).toBeInTheDocument();
		await userEvent.click(canvas.getByRole('button', { name: /expand incoming message/i }));
		await waitFor(() => expect(canvas.getByText(/Both servers are in use/)).toBeVisible());
		// The body names its own job; only the other job is listed under it.
		await expect(canvas.getAllByText(/· job b/)).toHaveLength(1);
		await expect(canvas.queryByText(/· job b3tr9opx0 \(Start the SPA dev server\)/)).toBeNull();
		await expect(canvas.getByText(/· job b1mdfwbo1 \(Run the Storybook tests\)/)).toBeVisible();
	}}
>
	{#snippet template()}
		<div style="max-width: 640px; background: var(--surface-bg); padding: 16px;">
			<IncomingMailboxMessage
				message={COPIES[0]!.message}
				variant="delivered"
				sessionId={SESSION_ID}
				now={STATIC_NOW}
				turnIndex={null}
				query=""
				deliveries={COPIES}
			/>
		</div>
	{/snippet}
</Story>

<Story
	name="Folded notices sharing one time and request range"
	play={async ({ canvas }) => {
		await expect(canvas.getByText('3 notices · 3 jobs')).toBeInTheDocument();
		// The shared time and range are in the header once.
		await expect(canvas.getAllByText(/4579/)).toHaveLength(1);
		await userEvent.click(canvas.getByRole('button', { name: /expand incoming message/i }));
		await waitFor(() => expect(canvas.getAllByText(/^job b/)).toHaveLength(2));
		await expect(canvas.queryByText(/^job b3tr9opx0/)).toBeNull();
		await expect(canvas.queryAllByText(/#4579/)).toHaveLength(1);
		await expect(canvas.queryAllByText(/SAST/)).toHaveLength(1);
	}}
>
	{#snippet template()}
		<div style="max-width: 640px; background: var(--surface-bg); padding: 16px;">
			<IncomingMailboxMessage
				message={SAME_TIME[0]!.message}
				variant="delivered"
				sessionId={SESSION_ID}
				now={STATIC_NOW}
				turnIndex={null}
				query=""
				deliveries={SAME_TIME}
			/>
		</div>
	{/snippet}
</Story>
