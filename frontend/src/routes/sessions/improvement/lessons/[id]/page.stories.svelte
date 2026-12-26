<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { userEvent, expect, waitFor, within } from 'storybook/test';
	import LessonDetailPage from './+page.svelte';
	import {
		HARBOUR,
		HARBOUR_ON_LAPTOP,
		PROJECT_KEY_RE,
		TIDE_TABLES,
		stubKeyedProjects,
		withKeys
	} from '$lib/test-support/keyedProjects';
	import type { LessonDetailPageData } from './+page';
	import {
		LESSON_DETAIL_ARCHIVED,
		LESSON_DETAIL_FROM_FINDS,
		LESSON_DETAIL_LIVE,
		LESSON_DETAIL_RAW,
		LESSON_DETAIL_REJECTED,
		LESSON_DETAIL_RETIRED
	} from '$lib/test-support/improvementFixtures';
	import type { LessonDetail } from '$lib/api/improvement';
	import type { LessonChange } from '$lib/api/lessonFiling';
	import { formatDayClock } from '$lib/components/eval/evalReview';
	import { stubFetchJsonRouter, typed, type TypedBody } from '$lib/test-support/storyFetchStubs';

	function pageOf(lesson: LessonDetail): LessonDetailPageData {
		return { id: lesson.id, lesson, error: null };
	}

	/** Both corrections were given while one turn ran, so they name the same turn. */
	const OF_ONE_TURN_AND_OLDER: LessonDetail = {
		...LESSON_DETAIL_LIVE,
		correctionCount: 5,
		cases: LESSON_DETAIL_LIVE.cases.map((one) => ({ ...one, turn_id: 305 })),
		casesLeftOut: 3
	};

	/** Live for some hours, whatever the day: what the page says changes once 14 days have passed. */
	const LIVE_SINCE_LAST_NIGHT: LessonDetail = {
		...LESSON_DETAIL_FROM_FINDS,
		wentLiveAt: new Date(Date.now() - 8 * 3_600_000).toISOString()
	};

	const RAW_TIME = /\d{4}-\d\d-\d\dT\d\d:/;

	async function expectWrittenForPeople(page: HTMLElement): Promise<void> {
		await expect(page.textContent).not.toMatch(RAW_TIME);
		await expect(page.textContent).not.toContain('**');
	}

	let approvedBody: unknown = null;

	function router(method: string, url: string, body: unknown): TypedBody {
		if (method === 'POST' && url.includes(`/lessons/${LESSON_DETAIL_RAW.id}/approve`)) {
			approvedBody = body;
			return typed<{ id: number; stage: string }>({ id: LESSON_DETAIL_RAW.id, stage: 'daily' });
		}
		if (url.endsWith('/changes')) return typed<LessonChange[]>([]);
		return typed<Record<string, never>>({});
	}

	const KEY_OF_FOLDER = {
		'/home/operator/night-watch-notes': HARBOUR,
		'/home/operator/temet-proxy': HARBOUR_ON_LAPTOP,
		'/home/operator/tide-tables': TIDE_TABLES
	};

	const { Story } = defineMeta({
		title: 'Routes/SessionsImprovementLesson',
		component: LessonDetailPage,
		tags: ['autodocs'],
		parameters: { layout: 'fullscreen' },
		argTypes: { data: { control: false } },
		// Every lesson reads what changed its filing.
		loaders: [
			async () => {
				stubFetchJsonRouter(router);
				return {};
			}
		]
	});
</script>

<Story
	name="Default"
	loaders={[
		async () => {
			approvedBody = null;
			stubFetchJsonRouter(router);
			return {};
		}
	]}
	args={{ data: pageOf(LESSON_DETAIL_RAW) }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(
			canvas.getByRole('heading', { level: 1, name: 'Lesson waiting on you' })
		).toBeInTheDocument();
		await expect(canvas.getByText(/Read where it came from, then approve it/)).toBeInTheDocument();
		await expect(canvas.getByRole('link', { name: 'What the judge did' })).toHaveAttribute(
			'href',
			'/sessions/improvement'
		);

		// The spine: where it came from, each quote framed by who said it.
		await expect(
			canvas.getByRole('heading', { level: 2, name: 'Where it came from' })
		).toBeInTheDocument();
		await expect(canvas.getByText(/^1 correction · proposed by the judge/)).toBeInTheDocument();
		// Its only case is open: no row to click first.
		await expect(
			within(canvas.getByTestId('lesson-cases')).queryByRole('button')
		).not.toBeInTheDocument();
		await expect(canvas.getByText('You asked')).toBeInTheDocument();
		await expect(canvas.getByText('How the turn ended')).toBeInTheDocument();
		await expect(canvas.getByText('Your correction')).toBeInTheDocument();
		await expect(canvas.getByText(/This has been addressed i think before/)).toBeInTheDocument();
		await expectWrittenForPeople(canvasElement);

		// The judge's rationale is a collapsed band: hidden until opened.
		await expect(canvas.queryByText(/must be incorporated/)).not.toBeInTheDocument();
		const why = canvas.getByRole('button', { name: /Why the judge called this a correction/ });
		await expect(why).toHaveAttribute('aria-expanded', 'false');
		await userEvent.click(why);
		await expect(why).toHaveAttribute('aria-expanded', 'true');
		await expect(await canvas.findByText(/must be incorporated/)).toBeInTheDocument();

		// Similar earlier corrections: open by default.
		await expect(
			canvas.getByRole('button', { name: /Similar earlier corrections/ })
		).toHaveAttribute('aria-expanded', 'true');
		await expect(canvas.getByText('Fix the capture-DB retry loop')).toBeInTheDocument();

		// Not yet live: no "Since it went live" band.
		await expect(canvas.queryByText(/Since it went live/)).not.toBeInTheDocument();

		// The rail: editable while raw; its reset row is reserved but hidden until the text changes.
		const textarea = canvas.getByRole('textbox', { name: 'The rule' });
		await expect(textarea).toHaveValue('Leave the code better than you found it.');
		const reset = canvas.getByText("Reset to the judge's wording");
		await expect(reset).not.toBeVisible();
		const decide = canvas.getByRole('heading', { name: 'Decide' });
		const decideTop = decide.getBoundingClientRect().top;

		await userEvent.clear(textarea);
		await userEvent.type(textarea, 'Leave the code better than you found it, always.');
		await expect(reset).toBeVisible();
		await expect(Math.abs(decide.getBoundingClientRect().top - decideTop)).toBeLessThan(2);
		await expect(canvas.getByTestId('lesson-action-effect')).toBeInTheDocument();

		const filing = canvas.getByRole('region', { name: 'Filing' });
		await expect(within(filing).getByRole('textbox', { name: 'Topic' })).toHaveValue(
			'release-notes'
		);
		await expect(within(filing).getByRole('radio', { name: /^Every session/ })).toBeChecked();
		await expect(await canvas.findByText('Its filing has not changed.')).toBeInTheDocument();

		// Reject shows the reasons; rejecting again cancels them.
		const rejectButton = canvas.getByRole('button', { name: 'Reject' });
		await userEvent.click(rejectButton);
		await expect(rejectButton).toHaveAttribute('aria-expanded', 'true');
		const reasons = canvas.getByRole('group', { name: 'Why reject it?' });
		await expect(
			within(reasons).getByRole('button', { name: 'Too specific to be a general rule' })
		).toBeInTheDocument();
		// They go across the page, between the two columns and the filing.
		const box = (element: Element) => element.getBoundingClientRect();
		const across = document.getElementById(rejectButton.getAttribute('aria-controls')!)!;
		const columns = canvasElement.querySelector('.les-work')!;
		await expect(box(across).width).toBeCloseTo(box(columns).width, 0);
		await expect(box(across).top).toBeGreaterThan(box(columns).bottom);
		await expect(box(across).bottom).toBeLessThan(box(filing).top);
		await userEvent.click(within(reasons).getByRole('textbox', { name: /^Something else/ }));
		await userEvent.keyboard('{Escape}');
		await expect(canvas.queryByRole('group', { name: 'Why reject it?' })).not.toBeInTheDocument();
		await expect(rejectButton).toHaveFocus();

		const band = decide.closest('section')!;
		const bandHeight = band.getBoundingClientRect().height;

		await userEvent.click(canvas.getByRole('button', { name: 'Approve' }));
		await waitFor(() =>
			expect(approvedBody).toMatchObject({
				text: 'Leave the code better than you found it, always.'
			})
		);
		await expect(await canvas.findByText('Approved')).toBeInTheDocument();
		await expect(
			canvas.getByRole('heading', { level: 1, name: 'Approved lesson' })
		).toBeInTheDocument();
		await expect(canvas.getByText(/^You approved it on /)).toBeInTheDocument();
		await expect(canvas.queryByRole('button', { name: 'Reject' })).not.toBeInTheDocument();
		await expect(within(band).getByRole('status')).toHaveTextContent('Lesson approved.');
		await expect(canvas.getByText('Approved')).toHaveFocus();
		await expect(band.getBoundingClientRect().height).toBe(bandHeight);
		await expect(textarea).toHaveAttribute('readonly');
		await expect(textarea).toHaveValue('Leave the code better than you found it, always.');
	}}
/>

<Story
	name="Retired"
	loaders={[
		async () => {
			stubFetchJsonRouter(router);
			return {};
		}
	]}
	args={{ data: pageOf(LESSON_DETAIL_RETIRED) }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(
			canvas.getByRole('heading', { level: 1, name: 'Approved lesson, no longer sent' })
		).toBeInTheDocument();
		await expect(
			canvas.getByText(/A newer lesson replaced it on .*, so no session gets it/)
		).toBeInTheDocument();
		await expect(
			canvas.getByRole('heading', { level: 2, name: 'Since it went live' })
		).toBeInTheDocument();
		await expect(canvas.getByTestId('lesson-supply')).toHaveTextContent('with 12 judged uses.');
		await expect(canvas.queryByText(/Its effect on the project/)).not.toBeInTheDocument();
		const outcomes = canvas.getByTestId('lesson-outcomes');
		await expect(outcomes).toHaveTextContent('Followed in 1, corrected anyway in 2, ignored in 9.');
		const retired = canvas.getByTestId('lesson-retired');
		await expect(retired).toHaveTextContent(/^No longer sent: /);
		await expect(retired).toHaveTextContent(/Contradicted by the newer lesson 68/);
		await expect(
			within(retired).getByRole('link', { name: 'Read the newer lesson' })
		).toHaveAttribute('href', '/sessions/improvement/lessons/68');
	}}
/>

<Story
	name="Six finds"
	args={{ data: pageOf(LIVE_SINCE_LAST_NIGHT) }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText(/^Left out 6 times · proposed by the judge/)).toBeInTheDocument();
		const cases = within(canvas.getByTestId('lesson-cases'));
		const rows = cases.getAllByRole('button');
		await expect(rows).toHaveLength(6);
		await expect(rows[0]).toHaveTextContent(/Two things were missing\..*still called the button/);
		await expect(cases.getAllByRole('link')).toHaveLength(6);
		await expect(cases.getByRole('link', { name: 'Close the slipway in winter' })).toHaveAttribute(
			'href',
			`/sessions/${LESSON_DETAIL_FROM_FINDS.cases[1]!.session_id}`
		);
		await expect(canvas.queryByTestId('lesson-cases-left-out')).not.toBeInTheDocument();

		for (const row of rows) await userEvent.click(row);
		await waitFor(() => expect(cases.getAllByText('What it had left out')).toHaveLength(6));
		await expect(cases.getAllByText('What it had been asked')).toHaveLength(6);
		await expect(cases.getAllByText('What it had said when it was done')).toHaveLength(6);
		await expect(cases.getByText(/The pictures do not show the button\.$/)).toBeInTheDocument();

		const live = formatDayClock(LIVE_SINCE_LAST_NIGHT.wentLiveAt);
		await expect(canvas.getByTestId('lesson-supply')).toHaveTextContent(
			`Sent to 1 session since ${live}, with 0 judged uses. Its effect on the project shows once 20 turns from the 14 days before and 20 from the 14 days after are judged; so far 36 and 2.`
		);
		await expect(canvas.getByText(/^The judge approved it by itself on /)).toBeInTheDocument();
		await expect(canvas.queryByRole('heading', { name: 'Decide' })).not.toBeInTheDocument();
		await expect(
			canvas.getByRole('button', { name: 'Why the judge made this a rule' })
		).toBeInTheDocument();
		await expectWrittenForPeople(canvasElement);
	}}
/>

<Story
	name="Approved"
	args={{ data: pageOf(OF_ONE_TURN_AND_OLDER) }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(
			canvas.getByRole('heading', { level: 1, name: 'Approved lesson' })
		).toBeInTheDocument();
		await expect(
			canvas.getByText(/^You approved it on .*ask a session to delete lesson 68\.$/)
		).toBeInTheDocument();
		await expect(canvas.queryByText(/then approve it/)).not.toBeInTheDocument();
		await expect(canvas.queryByRole('heading', { name: 'Decide' })).not.toBeInTheDocument();
		await expect(within(canvas.getByTestId('lesson-cases')).getAllByRole('button')).toHaveLength(2);
		await expect(canvas.getByTestId('lesson-cases-left-out')).toHaveTextContent(
			'3 older ones are not shown.'
		);
		await expect(canvas.getByText(/^Fewer corrections/)).toBeInTheDocument();
		await expectWrittenForPeople(canvasElement);
	}}
/>

<Story
	name="Rejected"
	args={{ data: pageOf(LESSON_DETAIL_REJECTED) }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(
			canvas.getByRole('heading', { level: 1, name: 'Rejected lesson' })
		).toBeInTheDocument();
		await expect(canvas.getByText(/^You rejected it on /)).toBeInTheDocument();
		await expect(canvas.getByRole('link', { name: "its project's page" })).toHaveAttribute(
			'href',
			`/projects/${encodeURIComponent('/home/operator/night-watch-notes')}`
		);
		await expectWrittenForPeople(canvasElement);
	}}
/>

<Story
	name="Archived"
	args={{ data: pageOf(LESSON_DETAIL_ARCHIVED) }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(
			canvas.getByRole('heading', { level: 1, name: 'Archived lesson' })
		).toBeInTheDocument();
		await expect(
			canvas.getByText(/^It was archived on .* because another lesson says the same/)
		).toBeInTheDocument();
		await expect(canvas.queryByRole('button', { name: 'Approve' })).not.toBeInTheDocument();
		await expect(canvas.getByText('An archived lesson cannot be filed.')).toBeInTheDocument();
		await expect(canvas.queryByRole('textbox', { name: 'Topic' })).not.toBeInTheDocument();
	}}
/>

<Story
	name="Projects without a folder"
	loaders={[
		async () => {
			stubFetchJsonRouter(router);
			stubKeyedProjects(KEY_OF_FOLDER);
			return {};
		}
	]}
	args={{ data: pageOf(withKeys(LESSON_DETAIL_LIVE, KEY_OF_FOLDER)) }}
	play={async ({ canvasElement }) => {
		await waitFor(() =>
			expect(canvasElement.textContent).toContain('harbour (/srv/harbour on lighthouse)')
		);
		await expect(canvasElement.textContent).not.toMatch(PROJECT_KEY_RE);
	}}
/>
