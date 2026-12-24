import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { ResolvedPathname } from '$app/types';
import { projectNames } from '$lib/projectNames.svelte';
import { groupByProjectAndConversation } from './groupByConversation';

const HARBOUR = 'mike:0b1c2d3e-0000-4000-8000-000000000001';
const HARBOUR_TWIN = 'mike:0b1c2d3e-0000-4000-8000-000000000002';

beforeEach(() => {
	projectNames.learn([
		{ project_path: '/work/zeta', display_name: 'zeta' },
		{ project_path: '/work/alpha', display_name: 'alpha' },
		{ project_path: HARBOUR, display_name: 'harbour', root_path: '/srv/harbour' },
		{ project_path: HARBOUR_TWIN, display_name: 'harbour', root_path: '/srv/old/harbour' }
	]);
});

afterEach(() => projectNames.reset());

const item = (projectPath: string | null, sessionHref: string, id: number) => ({
	id,
	projectPath,
	sessionHref: sessionHref as ResolvedPathname,
	sessionTitle: `title ${sessionHref}`
});

describe('groupByProjectAndConversation', () => {
	it('groups by project then conversation, projects alphabetical with No project last', () => {
		const groups = groupByProjectAndConversation([
			item(null, '/s/x', 1),
			item('/work/zeta', '/s/a', 2),
			item('/work/alpha', '/s/b', 3),
			item('/work/zeta', '/s/c', 4),
			item('/work/zeta', '/s/a', 5)
		]);

		expect(groups.map((g) => g.projectPath)).toEqual(['/work/alpha', '/work/zeta', null]);
		const zeta = groups[1]!;
		expect(zeta.count).toBe(3);
		expect(zeta.conversations.map((c) => c.href)).toEqual(['/s/a', '/s/c']);
		expect(zeta.conversations[0]!.items.map((i) => i.id)).toEqual([2, 5]);
		expect(zeta.conversations[0]!.title).toBe('title /s/a');
	});

	it('keeps two projects with one name as two groups, told apart by their folder', () => {
		const groups = groupByProjectAndConversation([
			item(HARBOUR_TWIN, '/s/b', 1),
			item(HARBOUR, '/s/a', 2),
			item(HARBOUR_TWIN, '/s/b', 3)
		]);

		expect(groups.map((g) => [g.projectPath, g.count])).toEqual([
			[HARBOUR, 1],
			[HARBOUR_TWIN, 2]
		]);
		expect(groups.map((g) => projectNames.label(g.projectPath))).toEqual([
			'harbour (/srv/harbour)',
			'harbour (/srv/old/harbour)'
		]);
	});

	it('returns nothing for no items', () => {
		expect(groupByProjectAndConversation([])).toEqual([]);
	});
});
