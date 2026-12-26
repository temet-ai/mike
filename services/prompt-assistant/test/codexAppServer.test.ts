import { describe, expect, it } from 'vitest';
import { appServerArgs } from '../src/codex/appServer.js';

describe('appServerArgs', () => {
	it('leaves the address to Codex when capture is on', () => {
		expect(appServerArgs(true)).toEqual(['app-server']);
	});

	it('goes past mike when capture is off', () => {
		expect(appServerArgs(false)).toEqual(['app-server', '-c', 'openai_base_url=""']);
	});
});
