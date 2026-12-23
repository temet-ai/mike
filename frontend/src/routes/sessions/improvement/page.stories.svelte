<script module lang="ts">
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

	const DATA: ImprovementPageData = {
		candidates: LESSON_CANDIDATES,
		candidatesError: null,
		proposals: DIRECTIVE_PROPOSALS,
		proposalsError: null,
		summary: IMPROVEMENT_SUMMARY,
		summaryError: null,
		actions: ACTION_EFFECTS,
		actionsError: null,
		trend: TREND_RESPONSE,
		trendError: null,
		repeats: REPEATS,
		repeatsError: null,
		finishChecks: WEEK_WITH_FINDS,
		finishChecksError: null
	};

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
	args={{ data: DATA }}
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
		await expect(strip.getByRole('button', { name: /^Lessons: 4\./ })).toBeInTheDocument();
		await expect(strip.getByText('10 rejected')).toBeInTheDocument();
		await expect(strip.getByText('25%')).toBeInTheDocument();

		const lessonsTab = canvas.getByRole('tab', { name: /Lessons/ });
		const directivesTab = canvas.getByRole('tab', { name: /Directives/ });
		await expect(directivesTab).toHaveAttribute('aria-selected', 'true');
		await expect(canvas.getByText(/Never run `scripts\/gate` in a working tree/)).toBeVisible();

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
	args={{ data: withKeys(DATA, KEY_OF_FOLDER) }}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: { url: new URL('http://localhost/sessions/improvement'), params: {} }
			},
			navigation: { goto: gotoSpy }
		}
	}}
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
