#[cfg(any(test, feature = "test-seams"))]
mod import_graph;
mod keep;
mod language;
mod pattern_budget;
#[cfg(any(test, feature = "test-seams"))]
mod reachability;
mod rules;
mod scan;
mod source_tree;
pub mod wiring;

#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-seams"))]
pub use import_graph::{ImportGraph, build_import_graph};
pub use keep::{MARKER as KEEP_MARKER, MIN_WORDS as KEEP_MIN_WORDS};
pub use language::{grammars, language_for, language_name};
#[cfg(any(test, feature = "test-seams"))]
pub use reachability::{UnreachableFinding, check_reachability};
pub use rules::{RuleError, RuleInfo, RuleSet, SOURCE_BUILTIN, SOURCE_PROJECT, sgconfig_rule_dirs};
pub use scan::{Finding, Kept, Scan, new_findings, scan};
pub use source_tree::SourceFile;
#[cfg(any(test, feature = "test-seams"))]
pub use source_tree::read_source_tree;

pub const MAX_SCAN_BYTES: usize = 256 * 1024;
