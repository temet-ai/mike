import { afterEach, describe, expect, it, vi } from 'vitest';
import { NO_PROJECT_PATH, projectNames, type ProjectFacts } from './projectNames.svelte';

const HARBOUR = 'mike:0b1c2d3e-0000-4000-8000-000000000001';
const HARBOUR_TWIN = 'mike:0b1c2d3e-0000-4000-8000-000000000002';
const HERE = 'machine:7a7a7a7a-0000-4000-8000-000000000001';
const THERE = 'machine:7a7a7a7a-0000-4000-8000-000000000002';
const KEY = /(mike|machine):[0-9a-f]{8}/;

const ROWS: ProjectFacts[] = [
	{
		project_path: HARBOUR,
		custom_name: null,
		display_name: 'harbour-works',
		root_path: '/srv/harbour-works',
		machine_name: 'anvil'
	},
	{
		project_path: HERE,
		custom_name: null,
		display_name: 'anvil home',
		root_path: '/home/sam',
		machine_name: 'anvil',
		this_machine: true
	},
	{
		project_path: THERE,
		custom_name: null,
		display_name: 'tide home',
		root_path: '/home/sam',
		machine_name: 'tide',
		this_machine: false
	},
	{
		project_path: '/home/sam/work/ferry',
		custom_name: 'The ferry',
		display_name: 'work/ferry'
	},
	{ project_path: '/home/sam/work/lamps', custom_name: '  ', display_name: 'work/lamps' }
];

const listed = vi.hoisted(() => vi.fn());
vi.mock('$lib/api', () => ({ listProjects: listed }));

afterEach(() => {
	projectNames.reset();
	listed.mockReset();
});

describe('projectNames.name', () => {
	it('takes the custom name, then the display name, then the last folder', () => {
		projectNames.learn(ROWS);
		expect(projectNames.name('/home/sam/work/ferry')).toBe('The ferry');
		expect(projectNames.name('/home/sam/work/lamps')).toBe('work/lamps');
		expect(projectNames.name(HARBOUR)).toBe('harbour-works');
		listed.mockResolvedValue(ROWS);
		expect(projectNames.name('/home/sam/work/unlisted/')).toBe('unlisted');
	});

	it("names a machine's own project after the machine", () => {
		projectNames.learn(ROWS);
		expect(projectNames.name(HERE)).toBe('This machine');
		expect(projectNames.name(THERE)).toBe('tide');
	});

	it('says there is no project', () => {
		for (const none of [null, undefined, '', NO_PROJECT_PATH]) {
			expect(projectNames.name(none)).toBe('No project');
			expect(projectNames.label(none)).toBe('No project');
			expect(projectNames.place(none)).toBeNull();
		}
	});

	it('never shows a key, listed or not, before and after the list has loaded', () => {
		listed.mockResolvedValue([]);
		const keys = [HARBOUR, HERE, THERE, 'mike:ffffffff-0000-4000-8000-000000000009'];
		const shown = (): string[] =>
			keys.flatMap((key) => [
				projectNames.name(key),
				projectNames.label(key),
				projectNames.place(key) ?? ''
			]);
		const before = shown();
		projectNames.learn(ROWS);
		const after = shown();
		projectNames.learn([{ project_path: HARBOUR, display_name: HARBOUR }]);
		for (const text of [...before, ...after, ...shown()]) expect(text).not.toMatch(KEY);
		expect(projectNames.name(HARBOUR)).toBe('Unnamed project');
	});

	it('goes by a row the page has when it knows more than the list', () => {
		projectNames.learn(ROWS);
		expect(projectNames.name({ project_path: HARBOUR, custom_name: 'Harbour' })).toBe('Harbour');
	});

	it('goes by the list for the name mike gave a project, not by an older copy of it', () => {
		projectNames.learn(ROWS);
		expect(projectNames.name({ project_path: HARBOUR, display_name: 'old name' })).toBe(
			'harbour-works'
		);
	});

	it('tells a project that is not listed from a listed one of the same name', () => {
		projectNames.learn(ROWS);
		expect(projectNames.label('/srv/tide')).toBe('tide (/srv/tide)');
	});

	it('reads the list by itself on first use, and again for a path that is not in it', async () => {
		vi.useFakeTimers();
		listed
			.mockResolvedValueOnce(ROWS)
			.mockResolvedValueOnce([...ROWS, { project_path: HARBOUR_TWIN, display_name: 'breakwater' }]);
		expect(projectNames.name(HARBOUR)).toBe('…');
		await vi.advanceTimersByTimeAsync(0);
		expect(projectNames.name(HARBOUR)).toBe('harbour-works');
		expect(projectNames.name(HARBOUR_TWIN)).toBe('Unnamed project');
		expect(listed).toHaveBeenCalledTimes(1);
		await vi.advanceTimersByTimeAsync(30_000);
		projectNames.name(HARBOUR_TWIN);
		await vi.advanceTimersByTimeAsync(0);
		expect(projectNames.name(HARBOUR_TWIN)).toBe('breakwater');
		expect(listed).toHaveBeenCalledTimes(2);
		vi.useRealTimers();
	});
});

describe('two projects with one name', () => {
	const twin = (over: Partial<ProjectFacts>): ProjectFacts[] => [
		...ROWS,
		{ project_path: HARBOUR_TWIN, display_name: 'harbour-works', ...over }
	];

	it('are told apart by their folder', () => {
		projectNames.learn(twin({ root_path: '/srv/old/harbour-works', machine_name: 'anvil' }));
		expect(projectNames.label(HARBOUR)).toBe('harbour-works (/srv/harbour-works on anvil)');
		expect(projectNames.label(HARBOUR_TWIN)).toBe(
			'harbour-works (/srv/old/harbour-works on anvil)'
		);
		expect(projectNames.label(THERE)).toBe('tide');
	});

	it('are told apart by their machine when the folder is the same', () => {
		projectNames.learn(twin({ root_path: '/srv/harbour-works', machine_name: 'tide' }));
		expect(projectNames.label(HARBOUR)).toBe('harbour-works (/srv/harbour-works on anvil)');
		expect(projectNames.label(HARBOUR_TWIN)).toBe('harbour-works (/srv/harbour-works on tide)');
	});

	it('say so when one of them is in no folder', () => {
		projectNames.learn(twin({}));
		expect(projectNames.label(HARBOUR_TWIN)).toBe('harbour-works (no folder)');
	});
});

describe('projectNames.matches and compare', () => {
	it('finds a project by its name, its folder and its machine', () => {
		projectNames.learn(ROWS);
		for (const query of ['harbour', ' WORKS ', '/srv/', 'on anvil']) {
			expect(projectNames.matches(HARBOUR, query)).toBe(true);
		}
		expect(projectNames.matches(HARBOUR, 'ferry')).toBe(false);
		expect(projectNames.matches(null, 'no pro')).toBe(true);
	});

	it('sorts by name, with no project last', () => {
		projectNames.learn(ROWS);
		expect(
			[NO_PROJECT_PATH, THERE, '/home/sam/work/ferry', HARBOUR].sort(projectNames.compare)
		).toEqual([HARBOUR, '/home/sam/work/ferry', THERE, NO_PROJECT_PATH]);
	});
});
