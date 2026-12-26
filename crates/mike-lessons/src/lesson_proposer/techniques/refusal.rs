#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("no_steps_left")]
    NoStepsLeft,
    #[error("no_usable_answer")]
    NoUsableAnswer,
    #[error("not_worth_keeping")]
    NotWorthKeeping,
    #[error("field_missing")]
    FieldMissing,
    #[error("fields_mixed_up")]
    FieldsMixedUp,
    #[error("too_long")]
    TooLong,
    #[error("order_or_permission")]
    OrderOrPermission,
    #[error("private_detail")]
    PrivateDetail,
    #[error("past_a_guard")]
    PastAGuard,
    #[error("method_not_in_the_calls")]
    MethodNotShown,
    #[error("proof_not_in_the_results")]
    ProofNotShown,
    #[error("moved_or_corrected_since")]
    MovedOrCorrected,
    #[error("withdrawn_before: lesson {0}")]
    WithdrawnBefore(i64),
    #[error("covered_by: lesson {0}")]
    CoveredByLesson(i64),
    #[error("covered_by: {0}")]
    CoveredByFile(String),
    #[error("disagrees_with: {0}")]
    DisagreesWithFile(String),
    #[error("given_up")]
    GivenUp,
}
