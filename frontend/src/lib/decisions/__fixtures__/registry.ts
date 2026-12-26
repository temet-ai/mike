/** What each point's registration says: lane, question sets, subject, consumer, evidence, fallback, metric. */
export const REGISTRY: Record<
	string,
	{
		lane: 'waited' | 'soon' | 'background';
		variants: string[];
		subject: string;
		consumer: string;
		evidence: string;
		fallback: string;
		metric: string;
	}
> = {
	lesson_supply: {
		lane: 'waited',
		variants: ['lesson_supply_v5'],
		subject: 'Prompt request × lesson revision × exposure opportunity',
		consumer: 'Prompt assembly and delivery',
		evidence: 'A specific action after timely delivery, a result and a later correction',
		fallback: 'Keep mandatory guidance and use scoped relevance for cold starts',
		metric: 'Helpful deliveries per 100 eligible turns'
	},
	supply_verdict: {
		lane: 'background',
		variants: ['supply_verdict_v5', 'supply_verdict_program_v1'],
		subject: 'Supplied item ID × observation window × axis',
		consumer: 'Lesson ranking, outcome history and retirement',
		evidence: 'Exposure, an opportunity to follow the advice and an action receipt',
		fallback: 'Leave unsupported axes unknown',
		metric: 'Wrong retirements and precision by axis'
	},
	turn_judge: {
		lane: 'background',
		variants: ['turn_judge_program_v2', 'turn_judge_v4'],
		subject: 'Operator turn × stop request × axis',
		consumer: 'Turn history, corrections and unmet asks',
		evidence: 'Visible stop, fulfilled obligations and a linked genuine reply',
		fallback: 'Preserve verified facts and leave reaction unknown without a reply',
		metric: 'False delivery and indirect correction recall'
	},
	correction_classifier: {
		lane: 'soon',
		variants: ['correction_classifier_v2', 'correction_classifier_interjection_v2'],
		subject: 'Incoming message × referenced turn × stage',
		consumer: 'Ask ledger and stage correction proposals',
		evidence: 'Independent correction of an identified earlier turn',
		fallback: 'Retain ambiguous feedback for review',
		metric: 'Wrong target and missed corrections'
	},
	label_prelabel: {
		lane: 'background',
		variants: ['label_prelabel_v2'],
		subject: 'Turn ID × review batch × axis',
		consumer: 'Evaluation queue',
		evidence: 'Blinded review of the same turn and axis',
		fallback: 'Show the original turn without a suggestion',
		metric: 'Errors found per review'
	},
	session_judge: {
		lane: 'background',
		variants: ['session_judge_v2'],
		subject: 'Session × task scope × ending revision',
		consumer: 'Session review and retrieval',
		evidence: 'Accepted deliverables or reopened obligations for this task',
		fallback: 'Keep unresolved work visible',
		metric: 'False success and quality error'
	},
	change_author: {
		lane: 'background',
		variants: ['change_author_v6'],
		subject: 'Change event × worktree × path or ref',
		consumer: 'Change attribution and finding routing',
		evidence: 'Matching change to the same tree, path and blob',
		fallback: 'Leave ambiguous ownership unset',
		metric: 'Wrong names at equal coverage'
	},
	mail_reply_link: {
		lane: 'waited',
		variants: ['mail_reply_link_v1'],
		subject: 'Reply message × parent candidate set',
		consumer: 'Mail threading and follow-up',
		evidence: 'Explicit or corrected parent for this reply',
		fallback: 'Keep explicit links and leave uncertain parents unset',
		metric: 'Wrong parent and missed replies'
	},
	skill_trigger: {
		lane: 'background',
		variants: ['skill_trigger_v1'],
		subject: 'Draft skill revision × evaluation message × catalogue',
		consumer: 'Draft skill evaluation',
		evidence: 'Explicit invocation or rejection and verified use on the task',
		fallback: 'Leave unresolved drafts for review',
		metric: 'Missed skills and false triggers'
	},
	probe_session: {
		lane: 'background',
		variants: ['probe_session_v2'],
		subject: 'Session opening × classification time',
		consumer: 'Inclusion in analysis',
		evidence: 'Recorded test origin or verified real work',
		fallback: 'Retain a session of uncertain origin',
		metric: 'Real work excluded'
	},
	prod_detect: {
		lane: 'background',
		variants: ['prod_detect_v2'],
		subject: 'Prompt × outstanding ask',
		consumer: 'Correction filtering',
		evidence: 'A scoped continuation or correction of the preceding work',
		fallback: 'Preserve possible corrections',
		metric: 'Corrections suppressed'
	},
	directive: {
		lane: 'background',
		variants: ['directive_v2'],
		subject: 'Instruction span × action × affected resource',
		consumer: 'Dossier and permission checks',
		evidence: 'Operator instruction with subject, conditions and expiry',
		fallback: 'Never expand permission on uncertainty',
		metric: 'False grants and missed prohibitions'
	},
	diagnostic_phrase: {
		lane: 'background',
		variants: ['diagnostic_phrase_v3'],
		subject: 'Request × phrase span × detector revision',
		consumer: 'Diagnostic finding and reminder',
		evidence: 'Review of the exact matched span and its context',
		fallback: 'Preserve the original finding',
		metric: 'False reminders and missed findings'
	},
	blocked_dialog: {
		lane: 'waited',
		variants: ['blocked_dialog_v1'],
		subject: 'Terminal × prompt instance × runtime version',
		consumer: 'Launcher status',
		evidence: 'Typed runtime event or confirmed dialog kind',
		fallback: 'Report an unknown dialog without acting',
		metric: 'Wrong blocker by runtime version'
	},
	log_group: {
		lane: 'background',
		variants: ['log_group_v2'],
		subject: 'Two log event IDs × component version',
		consumer: 'Wright incident grouping',
		evidence: 'Confirmed shared cause or verified incident split',
		fallback: 'Keep distinct incidents separate',
		metric: 'False merges and fragmented incidents'
	},
	weasel_after: {
		lane: 'background',
		variants: ['weasel_after_v1'],
		subject: 'Stream × intercepted span × rule revision',
		consumer: 'Interception review',
		evidence: 'Review of an interrupted span and final response',
		fallback: 'Leave the interception policy unchanged',
		metric: 'False interruptions per 1,000 eligible streams'
	},
	thread_pick: {
		lane: 'waited',
		variants: ['thread_pick_v3'],
		subject: 'Request × candidate thread revisions',
		consumer: 'Keeper card delivery',
		evidence: 'An explicit reference or verified switch to the intended thread',
		fallback: 'Omit an uncertain card',
		metric: 'Wrong cards and missed continuations'
	},
	thread_status: {
		lane: 'background',
		variants: ['thread_status_v1'],
		subject: 'Thread × checkpoint revision',
		consumer: 'Status suggestion',
		evidence: 'Exact owner transition or continued work on this scope',
		fallback: 'Leave the status unchanged',
		metric: 'Premature closure suggestions'
	},
	recall_topic: {
		lane: 'waited',
		variants: ['recall_topic_v1'],
		subject: 'Recall request × typed topic × catalogue',
		consumer: 'Recall injection',
		evidence: 'Verified alias or disambiguated retry with known target',
		fallback: 'Keep the original topic unresolved',
		metric: 'Wrong topic supplied'
	},
	lesson_shape: {
		lane: 'background',
		variants: ['lesson_shape_v1'],
		subject: 'Proposal revision × rule',
		consumer: 'Proposal rewrite or retention',
		evidence: 'Reviewed rewrite, retention or rejection for this revision',
		fallback: 'Preserve the proposal',
		metric: 'Reusable instructions lost'
	},
	lesson_audience: {
		lane: 'background',
		variants: ['lesson_audience_v1'],
		subject: 'Lesson revision × audience',
		consumer: 'Lesson eligibility',
		evidence: 'Explicit scope and reviewed audience correction',
		fallback: 'Preserve all scope restrictions',
		metric: 'Out-of-scope deliveries'
	},
	topic_assign: {
		lane: 'background',
		variants: ['topic_assign_v1'],
		subject: 'Proposed lesson × topic catalogue',
		consumer: 'Topic filing',
		evidence: 'Authored topic or verified move of the lesson',
		fallback: 'Leave unresolved assignments open',
		metric: 'Repeated moves and fragmentation'
	},
	topic_merge: {
		lane: 'background',
		variants: ['topic_merge_v3'],
		subject: 'Topic pair × membership revisions',
		consumer: 'Topic consolidation',
		evidence: 'Reviewed merge with survivor, rejection or reversal',
		fallback: 'Keep both topics',
		metric: 'Mistaken merges and broken aliases'
	},
	lesson_relation: {
		lane: 'background',
		variants: ['lesson_relation_v3'],
		subject: 'Ordered pair of lesson revisions × relation or citation',
		consumer: 'Lesson graph',
		evidence: 'Reviewed type, direction and verified citations',
		fallback: 'Leave the relation unset',
		metric: 'Missed contradictions and false supersession'
	},
	lesson_relate: {
		lane: 'background',
		variants: ['lesson_relate_v1', 'lesson_relate_placement_v2'],
		subject: 'Proposed revision × neighbour or destination',
		consumer: 'Write-time reconciliation and placement',
		evidence: 'Reviewed action, survivor and destination for this proposal',
		fallback: 'Keep a recoverable proposal',
		metric: 'Unique guidance lost'
	},
	proposal_order: {
		lane: 'background',
		variants: ['proposal_order_v1'],
		subject: 'Review impression × proposal revision',
		consumer: 'Review queue',
		evidence: 'Observed impression and review disposition',
		fallback: 'Order by age',
		metric: 'Useful acceptances on the first page'
	},
	search_grade: {
		lane: 'background',
		variants: ['search_grade_v1'],
		subject: 'Search request × result revision × position',
		consumer: 'Search tuning',
		evidence: 'Use of a specific result or confirmed irrelevance',
		fallback: 'Preserve the existing search order',
		metric: 'Verified use recall at five'
	},
	semantic_tag: {
		lane: 'background',
		variants: ['semantic_tag_v1'],
		subject: 'Correction event × anchor set',
		consumer: 'Pattern index',
		evidence: 'Reviewed tag, corrected assignment or confirmed absence',
		fallback: 'Leave uncertain cases unassigned',
		metric: 'Macro F1 and cluster contamination'
	},
	repeats_group: {
		lane: 'background',
		variants: ['repeats_group_v2'],
		subject: 'Two ask IDs × clustering policy',
		consumer: 'Recurring request groups',
		evidence: 'Explicit restatement or verified different objectives',
		fallback: 'Keep ambiguous requests separate',
		metric: 'False joins and missed repeats'
	},
	project_merge: {
		lane: 'waited',
		variants: ['project_merge_v1'],
		subject: 'Project pair × repository lineage',
		consumer: 'Project reconciliation',
		evidence: 'Confirmed project identity, rejection or reversal',
		fallback: 'Leave projects separate',
		metric: 'False joins and missed duplicates'
	},
	fleet_stop_check: {
		lane: 'waited',
		variants: ['fleet_stop_check_v1'],
		subject: 'Run × seat × task generation × stop',
		consumer: 'Stop or push-back',
		evidence: 'Verified outstanding obligation or acceptance on this revision',
		fallback: 'Enforce required proofs and the limit on repeat pushes',
		metric: 'Premature exits and needless pushes'
	},
	fleet_wake_check: {
		lane: 'waited',
		variants: ['fleet_wake_check_v1'],
		subject: 'Recipient seat × message × pending dependency',
		consumer: 'Wake scheduling',
		evidence: 'Message-linked action or missed dependency on deferral',
		fallback: 'Preserve required messages and delivery guarantees',
		metric: 'Missed wakes and unnecessary interruptions'
	},
	fleet_triage: {
		lane: 'soon',
		variants: ['fleet_triage_v2'],
		subject: 'Check receipt × command × tree',
		consumer: 'Retry and repair routing',
		evidence: 'Matched rerun with known changes to the tree and environment',
		fallback: 'Keep the retry limit',
		metric: 'Wasted retries and time to pass'
	},
	fleet_commit_message: {
		lane: 'waited',
		variants: ['fleet_commit_message_v2'],
		subject: 'Commit SHA × message revision × warning axis',
		consumer: 'Post-landing warning',
		evidence: 'Review of message accuracy and omissions against the landed diff',
		fallback: 'Issue advisory warnings only',
		metric: 'False warnings and missed omissions'
	},
	fleet_effort: {
		lane: 'background',
		variants: ['fleet_effort_v3'],
		subject: 'Run × seat × step × request span',
		consumer: 'Token allocation report',
		evidence: 'Execution, coordination and verified wait intervals',
		fallback: 'Report unclassified effort separately',
		metric: 'Absolute error in token share per run'
	},
	gate_blame: {
		lane: 'soon',
		variants: ['gate_blame_v1'],
		subject: 'Gate failure × regression range × candidate commit',
		consumer: 'Suspect attribution',
		evidence: 'Isolated first failing revision or confirmed repair',
		fallback: 'Leave the suspect unset',
		metric: 'False attribution at equal coverage'
	},
	leaf_judge: {
		lane: 'soon',
		variants: ['leaf_judge_v6'],
		subject: 'Task × revision × criterion × clause',
		consumer: 'Acceptance gate',
		evidence: 'Independent proof or counterexample for each clause on this tree',
		fallback: 'Defer missing proof and enforce required checks',
		metric: 'False passes, false failures and deferrals'
	},
	problem_solver: {
		lane: 'soon',
		variants: ['problem_solver_v1'],
		subject: 'Incident × intervention × attempt',
		consumer: 'Coordinator remedy',
		evidence: 'Executed remedy and independent resolution or reversal',
		fallback: 'Escalate within the existing authority policy',
		metric: 'Reopened incidents and cost of resolution'
	},
	needs_operator: {
		lane: 'waited',
		variants: ['needs_operator_v1'],
		subject: 'Escalation ID × routing hop',
		consumer: 'Operator inbox',
		evidence: 'Verified resolver and required authority',
		fallback: 'Keep a request visible to the operator',
		metric: 'Missed escalations and avoidable interruptions'
	},
	code_finding_keep: {
		lane: 'waited',
		variants: ['code_finding_keep_v1'],
		subject: 'Finding × file revision × exception',
		consumer: 'Scan disposition',
		evidence: 'Review of a specific exception on the scanned revision',
		fallback: 'Keep the finding open',
		metric: 'Wrong waivers and valid exceptions rejected'
	},
	docs_agent: {
		lane: 'background',
		variants: ['docs_agent_v1'],
		subject: 'Invocation × base and head × category',
		consumer: 'Documentation analysis script',
		evidence: 'Verified contract change or explicit disposition by category',
		fallback: 'Preserve deterministic documentation requirements',
		metric: 'Missed categories and unnecessary changes'
	}
};
