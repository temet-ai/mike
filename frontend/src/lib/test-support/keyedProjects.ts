import type { FleetProjectSummary } from '$lib/fleet/types';

type KeyedProject = FleetProjectSummary & { project_id: number; project_uuid: string };

export const HARBOUR = 'mike:0b1c2d3e-0000-4000-8000-000000000001';
export const HARBOUR_ON_LAPTOP = 'mike:0b1c2d3e-0000-4000-8000-000000000002';
export const TIDE_TABLES = 'mike:0b1c2d3e-0000-4000-8000-000000000003';
export const THIS_MACHINE = 'machine:4a5b6c7d-0000-4000-8000-000000000004';
export const LAPTOP = 'machine:4a5b6c7d-0000-4000-8000-000000000005';

function keyed(
	row: Pick<KeyedProject, 'project_path' | 'project_id' | 'project_uuid' | 'display_name'> &
		Partial<KeyedProject>
): KeyedProject {
	return {
		session_count: 12,
		request_count: 340,
		first_seen: '2026-07-01T08:00:00Z',
		last_seen: '2026-08-10T12:00:00Z',
		pinned: false,
		custom_name: null,
		...row
	};
}

/**
 * Projects that are not one folder, so their path is a key: three matched by their repositories,
 * two of them with one name, and the own projects of two machines.
 */
export const KEYED_PROJECTS: KeyedProject[] = [
	keyed({
		project_path: HARBOUR,
		project_uuid: '0b1c2d3e-0000-4000-8000-000000000001',
		project_id: 901,
		display_name: 'harbour',
		root_path: '/srv/harbour',
		machine_name: 'lighthouse'
	}),
	keyed({
		project_path: HARBOUR_ON_LAPTOP,
		project_uuid: '0b1c2d3e-0000-4000-8000-000000000002',
		project_id: 902,
		display_name: 'harbour',
		root_path: '/Users/sam/code/harbour',
		machine_name: 'laptop'
	}),
	keyed({
		project_path: TIDE_TABLES,
		project_uuid: '0b1c2d3e-0000-4000-8000-000000000003',
		project_id: 903,
		display_name: 'tide-tables',
		custom_name: 'Tide tables',
		root_path: '/srv/tide-tables',
		machine_name: 'lighthouse'
	}),
	keyed({
		project_path: THIS_MACHINE,
		project_uuid: '4a5b6c7d-0000-4000-8000-000000000004',
		project_id: 904,
		display_name: 'lighthouse home',
		root_path: '/home/sam',
		machine_name: 'lighthouse',
		this_machine: true
	}),
	keyed({
		project_path: LAPTOP,
		project_uuid: '4a5b6c7d-0000-4000-8000-000000000005',
		project_id: 905,
		display_name: 'laptop home',
		root_path: '/Users/sam',
		machine_name: 'laptop'
	})
];

/** What no page may show: the key of a project, as far as a reader would recognise it. */
export const PROJECT_KEY_RE = /(mike|machine):[0-9a-f]{8}/;

/** The same data with projects that are folders replaced by projects that have a key. */
export function withKeys<T>(data: T, keyOfFolder: Record<string, string>): T {
	let text = JSON.stringify(data);
	for (const [folder, key] of Object.entries(keyOfFolder)) {
		text = text.replaceAll(JSON.stringify(folder), JSON.stringify(key));
	}
	return JSON.parse(text) as T;
}

/**
 * Puts keys in what the story's own fetch stub answers, and answers the project list with
 * `KEYED_PROJECTS`. Call it after the story has set its stub.
 */
export function stubKeyedProjects(keyOfFolder: Record<string, string>): void {
	const inner = globalThis.fetch;
	globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
		const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
		if (/\/api\/projects(\?|$)/.test(url)) return Response.json(KEYED_PROJECTS);
		const answer = await inner(input, init);
		if (!answer.ok) return answer;
		return Response.json(withKeys(await answer.json(), keyOfFolder));
	}) as typeof fetch;
}
