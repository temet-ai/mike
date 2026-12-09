import { listProjects } from '$lib/api';
import { getScheduledJobs } from '$lib/api/scheduledJobs';
import { projectGroupName } from './projectGroupName';

/**
 * The facts `projectGroupName` needs besides the path: each project's custom name and this
 * machine's uuid. Call once from a component's setup; `groupName(path)` then names a group the
 * same way on /sessions and on Home.
 */
export function createProjectNaming(): { groupName: (path: string) => string } {
	let customNames = $state<Record<string, string>>({});
	let thisMachineUuid = $state<string | null>(null);

	void listProjects()
		.then((rows) => {
			customNames = Object.fromEntries(
				rows.flatMap((p) => (p.custom_name ? [[p.project_path, p.custom_name]] : []))
			);
		})
		.catch(() => {
			customNames = {};
		});
	void getScheduledJobs()
		.then((r) => {
			thisMachineUuid = r.machine_uuid;
		})
		.catch(() => {
			thisMachineUuid = null;
		});

	return { groupName: (path) => projectGroupName(path, customNames[path], thisMachineUuid) };
}
