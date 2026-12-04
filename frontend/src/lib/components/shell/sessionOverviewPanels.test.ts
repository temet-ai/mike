import { describe, expect, it } from 'vitest';
import { topGridPanels } from './sessionOverviewPanels';

describe('topGridPanels', () => {
	it('hides both panels once the fetch settled with nothing to list', () => {
		expect(topGridPanels({ loading: false, error: null, changedFiles: 0, agentGroups: 0 })).toEqual(
			{
				files: false,
				agents: false
			}
		);
	});

	it('shows both while loading and on error', () => {
		const loading = topGridPanels({ loading: true, error: null, changedFiles: 0, agentGroups: 0 });
		expect(loading).toEqual({ files: true, agents: true });
		const failed = topGridPanels({
			loading: false,
			error: 'boom',
			changedFiles: 0,
			agentGroups: 0
		});
		expect(failed).toEqual({ files: true, agents: true });
	});

	it('shows only the panel that has rows', () => {
		expect(topGridPanels({ loading: false, error: null, changedFiles: 2, agentGroups: 0 })).toEqual(
			{
				files: true,
				agents: false
			}
		);
		expect(topGridPanels({ loading: false, error: null, changedFiles: 0, agentGroups: 1 })).toEqual(
			{
				files: false,
				agents: true
			}
		);
	});
});
