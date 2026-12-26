use std::time::Duration;

use sqlx::PgConnection;

use super::accept::{Acceptance, Accepted, Embedded, pass_over};
use super::assessment::Decision;
use super::decide::{Decided, Rewording, decide, entry};
use super::evidence::Material;
use super::prompt::{Answer, Input, Request, Review, SYSTEM, schema};
use crate::analysis::EmbeddingService;
use crate::lesson_proposer::maintenance::{self, Reservation};
use crate::lesson_proposer::{ProposerDeps, dedupe};
use crate::llm::{LlmCallContext, LlmError};
use crate::store::persistence::lessons::maintenance_budget::{MaintenancePass, RefusalReason};
use crate::store::persistence::lessons::shape_apply::RuleEmbedding;
use crate::store::persistence::project_review::{self as store, ReviewClaim};
use crate::store::persistence::project_work::Progress;
use crate::store::persistence::{PersistError, PersistHandle};

const CALL_TIME: Duration = Duration::from_secs(240);
const EMBED_TIME: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unanswered {
    Refused(String),
    Failed(String),
}

pub trait Reviewer {
    fn model(&self) -> &str;
    fn ask(&self, user: &str) -> impl Future<Output = Result<Answer, Unanswered>> + Send;
}

pub struct ModelReviewer<'a> {
    pub deps: &'a ProposerDeps<'a>,
}

impl Reviewer for ModelReviewer<'_> {
    fn model(&self) -> &str {
        self.deps.llm.model()
    }

    async fn ask(&self, user: &str) -> Result<Answer, Unanswered> {
        const PASS: MaintenancePass = MaintenancePass::ProjectReview;
        match maintenance::reserve(self.deps, PASS).await {
            Reservation::Reserved => {}
            Reservation::Refused => {
                return Err(Unanswered::Refused("no model call is left for now".into()));
            }
            Reservation::Failed => {
                return Err(Unanswered::Failed("the call could not be counted".into()));
            }
        }
        let llm = self
            .deps
            .llm
            .with_call_context(LlmCallContext::for_session(None, super::accept::DECIDED_BY));
        let call = llm.verdict::<Answer>(SYSTEM, user, schema());
        match tokio::time::timeout(CALL_TIME, call).await {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(error)) => Err(self.unanswered(&error).await),
            Err(_) => Err(Unanswered::Failed(format!(
                "no answer within {} seconds",
                CALL_TIME.as_secs()
            ))),
        }
    }
}

impl ModelReviewer<'_> {
    async fn unanswered(&self, error: &LlmError) -> Unanswered {
        if !error.is_refusal() {
            return Unanswered::Failed(error.to_string());
        }
        let pass = MaintenancePass::ProjectReview;
        maintenance::note_refusal(self.deps, pass, RefusalReason::ProviderLimit).await;
        Unanswered::Refused(error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Accepted(Accepted),
    NothingToAsk { verdicts: usize },
    Refused(String),
    Failed(String),
    Dropped,
}

pub struct Desk<'a> {
    pub persist: &'a PersistHandle,
    pub embedding: &'a EmbeddingService,
    pub max_chars: usize,
}

pub async fn read_input(
    conn: &mut PgConnection,
    claim: &ReviewClaim,
    max_chars: usize,
) -> Result<Input, PersistError> {
    let work = &claim.work;
    let verdicts = store::waiting_verdicts(&mut *conn, work).await?;
    let mut ids: Vec<i64> = verdicts.iter().map(|v| v.lesson_id).collect();
    ids.sort_unstable();
    ids.dedup();
    let repeats = store::repeats_of(&mut *conn, &ids).await?;
    ids.extend(repeats.iter().flat_map(|(older, newer)| [older, newer]));
    ids.sort_unstable();
    ids.dedup();
    let lessons = store::lessons(&mut *conn, work, &ids).await?;
    Ok(Input {
        project: store::project_name(&mut *conn, work.project_id).await?,
        last: store::last_version(&mut *conn, work.id)
            .await?
            .unwrap_or_default(),
        material: Material {
            verdicts,
            lessons: lessons.into_iter().map(|l| (l.id, l)).collect(),
            repeats,
        },
        questions: store::asked(&mut *conn, work.id).await?,
        carried: store::carried(&mut *conn, work.id).await?,
        files: store::instruction_files(conn, work.project_id).await?,
        max_chars,
    })
}

impl Desk<'_> {
    pub async fn review(
        &self,
        claim: &ReviewClaim,
        reviewer: &impl Reviewer,
    ) -> Result<Outcome, PersistError> {
        let mut conn = self.persist.pool().acquire().await?;
        let input = read_input(&mut conn, claim, self.max_chars).await?;
        drop(conn);
        let request = match input.review() {
            Review::Ask(request) => request,
            Review::NothingToAsk { batch, through } => {
                let moved = pass_over(self.persist, claim, &input, &batch, through).await?;
                return Ok(if moved {
                    Outcome::NothingToAsk {
                        verdicts: batch.verdicts,
                    }
                } else {
                    Outcome::Dropped
                });
            }
        };
        match reviewer.ask(&request.user).await {
            Ok(answer) => {
                self.accept(claim, &input, &request, answer, reviewer.model())
                    .await
            }
            Err(Unanswered::Refused(why)) => self.put_back(claim, why).await,
            Err(Unanswered::Failed(why)) => {
                claim.work.fail(self.persist, &why).await?;
                Ok(Outcome::Failed(why))
            }
        }
    }

    async fn accept(
        &self,
        claim: &ReviewClaim,
        input: &Input,
        request: &Request,
        answer: Answer,
        model: &str,
    ) -> Result<Outcome, PersistError> {
        let mut decided = decide(answer, input, request);
        let embedded = self.embed(&mut decided).await;
        let acceptance = Acceptance {
            claim,
            input,
            request,
            model,
        };
        let accepted = acceptance.accept(self.persist, decided, embedded).await?;
        Ok(accepted.map_or(Outcome::Dropped, Outcome::Accepted))
    }

    async fn put_back(&self, claim: &ReviewClaim, why: String) -> Result<Outcome, PersistError> {
        let mut tx = self.persist.pool().begin().await?;
        if !claim.work.lock(&mut tx).await? {
            return Ok(Outcome::Dropped);
        }
        claim
            .work
            .wait(&mut tx, Progress::of(&claim.work), &why)
            .await?;
        tx.commit().await?;
        Ok(Outcome::Refused(why))
    }

    async fn embed(&self, decided: &mut Decided) -> Vec<Embedded> {
        let mut embedded = Vec::new();
        for rewording in std::mem::take(&mut decided.rewordings) {
            match self.vector(&rewording).await {
                Ok(embedding) => embedded.push(Embedded {
                    rewording,
                    embedding,
                }),
                Err(error) => {
                    tracing::warn!(lesson_id = rewording.lesson.id, %error, "project_review: a reworded lesson was not embedded; it is watched instead");
                    decided.entries.extend(rewording.lessons().map(|lesson| {
                        entry(lesson, Decision::Watch, &rewording.evidence)
                            .noted("not reworded: the embedder did not answer")
                    }));
                }
            }
        }
        embedded
    }

    async fn vector(&self, rewording: &Rewording) -> Result<RuleEmbedding, String> {
        let embedded = dedupe::embed_rule(self.embedding, &rewording.text);
        match tokio::time::timeout(EMBED_TIME, embedded).await {
            Ok(Ok(embedded)) => Ok(RuleEmbedding {
                vector: embedded.vector,
                model: embedded.model,
            }),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Err("no answer in time".to_owned()),
        }
    }
}
