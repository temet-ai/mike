<script module lang="ts">
	import { PAGE_VIEWPORT } from '../__harness__/PageBesideNav.svelte';
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, waitFor, within } from 'storybook/test';
	import ImprovementPage from './+page.svelte';
	import {
		HARBOUR,
		HARBOUR_ON_LAPTOP,
		PROJECT_KEY_RE,
		THIS_MACHINE,
		TIDE_TABLES,
		stubKeyedProjects,
		withKeys
	} from '$lib/test-support/keyedProjects';
	import type { ImprovementPageData } from './+page';
	import {
		ACTION_EFFECTS,
		DIRECTIVE_PROPOSALS,
		LESSON_CANDIDATES,
		IMPROVEMENT_SUMMARY,
		TREND_RESPONSE
	} from '$lib/test-support/improvementFixtures';
	import { REPEATS } from '$lib/test-support/repeatedAsksFixtures';
	import { OLDER_FIND, WEEK_WITH_FINDS } from '$lib/test-support/finishChecksFixtures';

	type Answers = { [Part in keyof ImprovementPageData]: Awaited<ImprovementPageData[Part]> };

	const ANSWERS: Answers = {
		candidates: { candidates: LESSON_CANDIDATES },
		proposals: { proposals: DIRECTIVE_PROPOSALS, next_cursor: null },
		summary: IMPROVEMENT_SUMMARY,
		actions: { actions: ACTION_EFFECTS },
		trend: TREND_RESPONSE,
		repeats: REPEATS,
		finishChecks: WEEK_WITH_FINDS
	};

	function answered(answers: Answers): ImprovementPageData {
		return Object.fromEntries(
			Object.entries(answers).map(([part, answer]) => [part, Promise.resolve(answer)])
		) as unknown as ImprovementPageData;
	}

	function never<T>(): Promise<T> {
		return new Promise(() => {});
	}

	function failed<T>(why: string): Promise<T> {
		const answer = Promise.reject<T>(new Error(why));
		answer.catch(() => {});
		return answer;
	}

	function json(body: unknown): Promise<Response> {
		return Promise.resolve(
			new Response(JSON.stringify(body), {
				status: 200,
				headers: { 'content-type': 'application/json' }
			})
		);
	}

	function fetchStub(input: RequestInfo | URL): Promise<Response> {
		const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
		if (url.includes('/api/improvement/lessons/') && url.endsWith('/approve')) {
			return json({ ok: true });
		}
		if (url.includes('/api/directive-proposals')) {
			return json({ proposals: DIRECTIVE_PROPOSALS, next_cursor: null });
		}
		if (url.includes('/api/improvement/finish-checks') && url.includes('before=9051')) {
			return json({ ...WEEK_WITH_FINDS, found: [OLDER_FIND], next_before: null });
		}
		return Promise.resolve(
			new Response(JSON.stringify({ error: 'unexpected fetch' }), {
				status: 503,
				headers: { 'content-type': 'application/json' }
			})
		);
	}

	const gotoSpy = fn(async () => {});

	const KEY_OF_FOLDER = {
		'/home/operator/temet-proxy': HARBOUR,
		'/home/operator/night-watch-notes': HARBOUR_ON_LAPTOP,
		'/home/operator/harbour-site': THIS_MACHINE,
		'/home/operator/tide-tables': TIDE_TABLES
	};

	const LESSONS_PAGE = {
		sveltekit_experimental: {
			state: {
				page: { url: new URL('http://localhost/sessions/improvement'), params: {} }
			},
			navigation: { goto: gotoSpy }
		}
	};

	const { Story } = defineMeta({
		title: 'Routes/SessionsImprovement',
		component: ImprovementPage,
		tags: ['autodocs'],
		parameters: { layout: 'fullscreen' },
		argTypes: { data: { control: false } }
	});
</script>

<Story
	name="Default"
	loaders={[
		async () => {
			globalThis.fetch = fetchStub as typeof globalThis.fetch;
			return {};
		}
	]}
	args={{ data: answered(ANSWERS) }}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL('http://localhost/sessions/improvement?waiting=directives'),
					params: {}
				}
			},
			navigation: { goto: gotoSpy }
		}
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(
			canvas.getByRole('heading', { level: 1, name: 'What the judge did' })
		).toBeInTheDocument();
		await expect(canvas.getByRole('heading', { name: 'Waiting for you' })).toBeInTheDocument();
		await expect(canvas.getByRole('heading', { name: 'Is it getting better' })).toBeInTheDocument();
		await expect(canvas.getByText(/not a controlled experiment/)).toBeInTheDocument();
		await expect(canvas.queryByText(/What happened/)).not.toBeInTheDocument();

		const strip = within(canvasElement.querySelector('[data-slot="improvement-strip"]')!);
		await expect(await strip.findByRole('button', { name: /^Lessons: 4\./ })).toBeInTheDocument();
		await expect(strip.getByText('10 rejected')).toBeInTheDocument();
		await expect(strip.getByText('25%')).toBeInTheDocument();

		const lessonsTab = canvas.getByRole('tab', { name: /Lessons/ });
		const directivesTab = canvas.getByRole('tab', { name: /Directives/ });
		await expect(directivesTab).toHaveAttribute('aria-selected', 'true');
		await expect(
			await canvas.findByText('scripts/gate', { selector: '[data-proposal-text] code' })
		).toBeVisible();

		await userEvent.click(lessonsTab);
		await expect(lessonsTab).toHaveAttribute('aria-selected', 'true');
		await waitFor(() =>
			expect(gotoSpy).toHaveBeenCalledWith('/sessions/improvement?waiting=lessons', {
				replace: true,
				reset: false
			})
		);
		await expect(lessonsTab).toHaveTextContent('Lessons4');
		const directivesLeft = directivesTab.getBoundingClientRect().left;

		const firstLesson = canvas.getAllByRole('article')[0]!;
		await userEvent.click(within(firstLesson).getByRole('button', { name: 'Approve' }));
		await waitFor(() => expect(within(firstLesson).getByText('Approved')).toBeInTheDocument());
		await expect(lessonsTab).toHaveTextContent('Lessons3');
		await expect(strip.getByRole('button', { name: /^Lessons: 3\./ })).toBeInTheDocument();
		await expect(directivesTab.getBoundingClientRect().left).toBe(directivesLeft);
		await expect(canvas.getAllByRole('article')[0]).toBe(firstLesson);

		const leftOut = within(canvas.getByRole('region', { name: 'What sessions had left out' }));
		await expect(leftOut.getByText('27 of 39 checks')).toBeInTheDocument();
		await userEvent.click(leftOut.getByRole('button', { name: 'Show older' }));
		await expect(
			await leftOut.findByRole('button', { name: /^The sheet still ran onto a second page/ })
		).toBeInTheDocument();
		await expect(leftOut.getAllByRole('article')).toHaveLength(WEEK_WITH_FINDS.found.length + 1);
		await expect(leftOut.queryByRole('button', { name: 'Show older' })).not.toBeInTheDocument();

		await expect(canvas.getByText(/Fewer corrections:/)).toBeInTheDocument();
		await expect(
			canvas.getByText(/22–28 Sep: 25% of turns labelled Corrected \(71 of\s+283\)/)
		).toBeInTheDocument();
	}}
/>

<Story
	name="Projects without a folder"
	loaders={[
		async () => {
			globalThis.fetch = fetchStub as typeof globalThis.fetch;
			stubKeyedProjects(KEY_OF_FOLDER);
			return {};
		}
	]}
	args={{ data: answered(withKeys(ANSWERS, KEY_OF_FOLDER)) }}
	parameters={LESSONS_PAGE}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		for (const place of ['/srv/harbour on lighthouse', '/Users/sam/code/harbour on laptop']) {
			await expect(
				await canvas.findByRole('heading', { level: 3, name: `harbour ${place}` })
			).toBeInTheDocument();
		}
		await expect(canvasElement.textContent).toContain('This machine');
		await expect(canvasElement.textContent).not.toMatch(PROJECT_KEY_RE);
	}}
/>

<Story
	name="While the slowest parts load"
	loaders={[
		async () => {
			globalThis.fetch = fetchStub as typeof globalThis.fetch;
			return {};
		}
	]}
	args={{ data: { ...answered(ANSWERS), trend: never(), actions: never(), repeats: never() } }}
	parameters={{ ...LESSONS_PAGE, ...PAGE_VIEWPORT.parameters }}
	globals={PAGE_VIEWPORT.globals}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(await canvas.findByRole('button', { name: /^Lessons: 4\./ })).toBeVisible();
		await expect(canvas.getByText('Leave the code better than you found it.')).toBeVisible();
		await expect(canvas.getByText('27 of 39 checks')).toBeInTheDocument();

		for (const words of [
			'Loading the trend…',
			'Loading what each action has done…',
			'Loading what you keep saying…'
		]) {
			await expect(canvas.getByText(words)).toHaveAttribute('role', 'status');
		}
		await expect(canvas.queryByText(/Not enough judged turns yet/)).not.toBeInTheDocument();
		await expect(canvas.queryByText(/No lessons or directives are active/)).not.toBeInTheDocument();
		await expect(canvas.queryByText(/Nothing you have said three times/)).not.toBeInTheDocument();
		await expect(canvas.queryByRole('alert')).not.toBeInTheDocument();

		// Nothing in the rail takes the focus yet, so the rail does, and the arrow keys scroll it. The
		// window has a width of its own here, because below 1200 px the rail stands under the lists.
		const rail = canvas.getByRole('complementary', { name: 'Is it getting better' });
		await expect(getComputedStyle(rail).overflowY).toBe('auto');
		rail.focus();
		await expect(rail).toHaveFocus();
		rail.blur();
	}}
/>

<Story
	name="When one part failed"
	loaders={[
		async () => {
			globalThis.fetch = fetchStub as typeof globalThis.fetch;
			return {};
		}
	]}
	args={{ data: { ...answered(ANSWERS), trend: failed('server error 503') } }}
	parameters={LESSONS_PAGE}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const trend = canvas.getByRole('region', { name: 'Weekly corrected share trend' });
		await expect(await within(trend).findByRole('alert')).toHaveTextContent('server error 503');
		await expect(canvas.getAllByRole('alert')).toHaveLength(1);

		await expect(canvas.getByRole('button', { name: /^Lessons: 4\./ })).toBeVisible();
		await expect(canvas.getByText('Leave the code better than you found it.')).toBeVisible();
		await expect(canvas.getByText('27 of 39 checks')).toBeInTheDocument();
		await expect(canvas.getByText(/Fewer corrections:/)).toBeInTheDocument();
	}}
/>
