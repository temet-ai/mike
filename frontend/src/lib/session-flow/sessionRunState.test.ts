import { describe, expect, it } from 'vitest';
import { agentsRunningLabel, runStateLabel } from './sessionRunState';

describe('run state words', () => {
	it('names the main thread and its agents in one phrase', () => {
		expect(runStateLabel(0, 0)).toBe('Idle');
		expect(runStateLabel(0, 2)).toBe('Idle · 2 agents running');
		expect(runStateLabel(1, 1)).toBe('1 in flight · 1 agent running');
		expect(agentsRunningLabel(1)).toBe('1 agent running');
	});
});
