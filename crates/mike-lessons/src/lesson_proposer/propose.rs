use chrono::Utc;
use serde_json::{Value, json};

use super::{ProposerDeps, SimilarCorrection, guidance, prompt};
use crate::dossier::view::types::AsOf;
use crate::llm::LlmError;
use crate::semantic::neighbours::Retriever;
use crate::semantic::retrieve::{Audience, QuerySubject, RetrievedKind, Scope, SemanticQuery};
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons::proposals::{CorrectionCandidate, ProposalSource};
use crate::store::persistence::project_knowledge::GuidanceRow;

const SIMILAR_K: usize = 3;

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

async fn similar_corrections(
    deps: &ProposerDeps<'_>,
    candidate: &CorrectionCandidate,
) -> Vec<SimilarCorrection> {
    let retriever = Retriever {
        persist: deps.persist,
        embedding: Some(deps.embedding),
        config: deps.semantic,
        live_consumer: true,
    };
    let query = SemanticQuery {
        subject: QuerySubject::ClosedTurn(candidate.operator_turn_id),
        audience: Audience::Internal,
        kinds: vec![RetrievedKind::Correction],
        scope: Scope::Project,
        as_of: AsOf::knowledge(Utc::now()),
        k: SIMILAR_K,
        offset: 0,
    };
    match retriever.neighbours(&query).await {
        Ok(set) => set
            .neighbours
            .into_iter()
            .map(|n| SimilarCorrection {
                item_id: n.item_id,
                similarity: n.similarity,
                origin_session_id: n.row.session_id,
                origin_turn_id: n.row.operator_turn_id,
                text: n.row.text,
            })
            .collect(),
        Err(e) => {
            tracing::debug!(error = %e, "lesson_proposer: similar-corrections lookup failed");
            Vec::new()
        }
    }
}

fn similar_to_json(similar: &[SimilarCorrection]) -> Value {
    json!(
        similar
            .iter()
            .map(|s| json!({
                "item_id": s.item_id,
                "similarity": s.similarity,
                "text": s.text,
                "origin_session_id": s.origin_session_id,
                "origin_turn_id": s.origin_turn_id,
            }))
            .collect::<Vec<_>>()
    )
}
