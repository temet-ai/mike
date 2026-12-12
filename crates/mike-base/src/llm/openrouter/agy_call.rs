use std::time::Instant;

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::call::CallUsage;
use super::{LlmError, OpenRouterClient};
use crate::llm::agy::{self, AgyRequest};

impl OpenRouterClient {
    pub async fn attempt_agy_verdict<T: DeserializeOwned>(
        &self,
        model: &str,
        system: &str,
        user: &str,
        schema: &Value,
    ) -> Result<(T, CallUsage), LlmError> {
        let started = Instant::now();
        let sent_body = self.cli_sent_body("agy", system, user, "");
        let request = AgyRequest {
            model,
            system,
            user,
            schema,
            timeout: agy::DEFAULT_TIMEOUT,
        };
        let client = self
            .shared_admitted(crate::llm::model_ref::Provider::Agy)
            .await?;
        let outcome = agy::run(agy::DEFAULT_BIN, request).await;
        client.finish_cli_verdict(started, &sent_body, outcome)
    }
}
