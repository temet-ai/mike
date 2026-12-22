import { describe, expect, it } from 'vitest';
import type { SessionEvaluationRow, SessionSteeringRow } from '$lib/api/steering';
import { mergeTimeline, outcomePhrase } from './steeringTimeline';

function evaluation(over: Partial<SessionEvaluationRow> = {}): SessionEvaluationRow {
	return {
		id: 1,
		uuid: 'e-1',
		steerer_id: 1,
		steerer_name: 'monitor-over-sleep',
		steerer_kind: 'refocus',
		operator_turn_id: 5,
		status: 'resolved',
		mode: 'live',
		question: null,
		trigger_point: 'turn_end',
		trigger_request_id: null,
		bundle_id: null,
		intervention_uuid: null,
		dispatched_at: '2026-11-14T10:00:00Z',
		resolved_at: null,
		verdict_json: null,
		confidence: null,
		reason: null,
		outcome_label: null,
		label_source: null,
		labelled_at: null,
		label_evidence: null,
		...over
	};
}

function row(
	id: number,
	created: string,
	evaluationUuid: string | null = null
): SessionSteeringRow {
	return {
		intervention_id: id,
		session_id: 's',
		session_uuid: 's',
		project_path: null,
		steerer_name: 'monitor-over-sleep',
		steerer_display_name: null,
		verdict: null,
		authority: null,
		mode: null,
		trigger_request_id: null,
		sent_request_id: null,
		sent_response_id: null,
		operator_turn_id: 5,
		gate_reason: null,
		off_thread_topic: null,
		confidence: null,
		anchor_text: null,
		verdict_json: null,
		payload_text: null,
		steerer_model: null,
		sent_at: null,
		processed_at: null,
		expires_at: null,
		reverted_at: null,
		revert_reason: null,
		created_at: created,
		evaluation_uuid: evaluationUuid
	};
}

describe('steering timeline', () => {
	it('joins an evaluation to its intervention and adds no row for one without', () => {
		const joined = evaluation();
		const merged = mergeTimeline(
			[row(10, '2026-11-14T10:00:00Z', 'e-1'), row(9, '2026-11-14T09:00:00Z')],
			[joined, evaluation({ id: 2, uuid: 'e-2' })]
		);
		expect(merged.map((e) => [e.key, e.evaluation])).toEqual([
			['i10', joined],
			['i9', null]
		]);
	});

	it('orders newest first and breaks ties by id', () => {
		const merged = mergeTimeline(
			[
				row(3, '2026-11-14T09:00:00Z'),
				row(1, '2026-11-14T10:00:00Z'),
				row(2, '2026-11-14T10:00:00Z')
			],
			[]
		);
		expect(merged.map((e) => e.row.intervention_id)).toEqual([2, 1, 3]);
	});

	it('words the outcome from the label', () => {
		expect(outcomePhrase(evaluation({ outcome_label: 'right' }))).toEqual({
			text: 'sent right',
			tone: 'correct'
		});
		expect(outcomePhrase(evaluation({ outcome_label: 'wrong' }))).toEqual({
			text: 'sent wrong',
			tone: 'wrong'
		});
		expect(outcomePhrase(evaluation())).toBeNull();
	});
});
