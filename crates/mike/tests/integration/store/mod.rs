mod fleet_lifecycle;
mod fleet_obligation_refresh;
pub(crate) mod support;

mod acceptance_criteria;
mod agents;
mod assemble;
mod compositions;
mod consolidation_audit;
mod feature_toggles;
mod filter_rules;
mod fleet_correlation;
mod id_resolvers;
mod judge;
mod launch;
mod lesson_injections;
mod lesson_relations;
mod lesson_relations_agreed;
mod lessons;
mod llm_calls;
mod llm_role_health;
mod mailbox;
mod memory_ask_ledger;
mod messages;
mod migrations;
mod model_usage;

#[path = "knowledge_ingest_noop.rs"]
mod knowledge_ingest_noop;
#[path = "knowledge_search_fixture.rs"]
mod knowledge_search_fixture;
#[path = "operator_turns/mod.rs"]
pub(crate) mod operator_turns;
#[path = "project_display_name.rs"]
mod project_display_name;
#[path = "project_knowledge.rs"]
mod project_knowledge;
#[path = "project_knowledge_identifiers.rs"]
mod project_knowledge_identifiers;
#[path = "project_knowledge_machine_written.rs"]
mod project_knowledge_machine_written;
#[path = "project_knowledge_own_turn.rs"]
mod project_knowledge_own_turn;
#[path = "project_knowledge_promise.rs"]
mod project_knowledge_promise;
#[path = "project_knowledge_recent.rs"]
mod project_knowledge_recent;
#[path = "project_knowledge_session_memory.rs"]
mod project_knowledge_session_memory;
#[path = "project_knowledge_session_overview.rs"]
mod project_knowledge_session_overview;
#[path = "project_knowledge_slots.rs"]
mod project_knowledge_slots;
#[path = "project_pin_ttl.rs"]
mod project_pin_ttl;
mod project_work_window;
#[path = "reconstruct.rs"]
mod reconstruct;

#[path = "rehydrate/mod.rs"]
pub(crate) mod rehydrate;
#[path = "remote_control/mod.rs"]
pub(crate) mod remote_control;
mod remote_control_link_health;
#[path = "retention.rs"]
mod retention;
mod scope_stage_b;
#[path = "session_action_list.rs"]
mod session_action_list;
#[path = "session_analyzer_overrides.rs"]
mod session_analyzer_overrides;
mod session_cap_figure;
#[path = "session_flow/mod.rs"]
mod session_flow;
#[path = "session_identity.rs"]
mod session_identity;
#[path = "session_notes.rs"]
mod session_notes;
#[path = "settings.rs"]
mod settings;
#[path = "startup_health.rs"]
mod startup_health;
#[path = "steering_evaluations.rs"]
mod steering_evaluations;
#[path = "steering_evaluations_api.rs"]
mod steering_evaluations_api;
#[path = "steering_session_notes.rs"]
mod steering_session_notes;
#[path = "tool_call_reads.rs"]
mod tool_call_reads;
#[path = "tool_errors/mod.rs"]
mod tool_errors;
mod worker_leases;
#[path = "workspace/mod.rs"]
pub(crate) mod workspace;
