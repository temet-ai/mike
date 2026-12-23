use super::{ProposerDeps, guidance, prompt, similar_corrections, similar_to_json};
use crate::llm::LlmError;
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons::proposals::{CorrectionCandidate, ProposalSource};
use crate::store::persistence::project_knowledge::GuidanceRow;

pub async fn propose(
    deps: &ProposerDeps<'_>,
    candidate: &CorrectionCandidate,
) -> Result<(SavedProposal, Vec<GuidanceRow>), LlmError> {
    let similar = similar_corrections(deps, candidate).await;
    let shown = guidance::closest(deps, candidate).await;
    let system = match candidate.source {
        ProposalSource::FinishCheck(_) => &deps.settings.finish_checks.prompt,
        ProposalSource::Verdict(_) | ProposalSource::Interjection { .. } => {
            &deps.settings.prompts.proposer
        }
    };
    let (proposed, usage) =
        prompt::call_proposer(deps.llm, system, candidate, &similar, &shown).await?;
    let saved = SavedProposal {
        candidate: candidate.clone(),
        proposed,
        similar: similar_to_json(&similar),
        model: deps.llm.model().to_owned(),
        cost_usd: usage.cost_usd,
        generation_id: usage.generation_id,
    };
    Ok((saved, shown))
}
