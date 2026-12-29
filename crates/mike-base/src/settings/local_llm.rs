use crate::llm::model_ref::ModelRef;

pub const LOCAL_URL_KEY: &str = "llm.local.url";
pub const LOCAL_KEY_ENV_KEY: &str = "llm.local.api_key_env";
pub const DEFAULT_LOCAL_KEY_ENV: &str = "MIKE_LOCAL_LLM_API_KEY";
pub const SIDE_CALL_MODELS_KEY: &str = "side_calls.models";
pub const SIDE_CALL_MODELS_OFF_KEY: &str = "side_calls.models_off";
pub const DEFAULT_SIDE_CALL_MODELS: [&str; 3] = [
    "local/gemma-4-12b",
    "openrouter/google/gemini-3.5-flash-lite",
    "claude/haiku",
];

pub fn default_side_call_models() -> Vec<String> {
    DEFAULT_SIDE_CALL_MODELS
        .iter()
        .map(|m| (*m).to_owned())
        .collect()
}

pub fn is_marked_off(model: &str, off: &[String]) -> bool {
    let model = ModelRef::parse(model.trim());
    off.iter()
        .any(|marked| ModelRef::parse(marked.trim()) == model)
}

pub fn without_marked_off(models: &[String], off: &[String]) -> Vec<String> {
    models
        .iter()
        .filter(|model| !is_marked_off(model, off))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(models: &[&str]) -> Vec<String> {
        models.iter().map(|model| (*model).to_owned()).collect()
    }

    #[test]
    fn marked_models_are_left_out_with_or_without_the_openrouter_prefix() {
        let models = names(&[
            "local/gemma-4-12b",
            "openrouter/google/flash",
            "vendor/other",
            "claude/haiku",
        ]);
        assert_eq!(without_marked_off(&models, &[]), models);
        assert_eq!(
            without_marked_off(
                &models,
                &names(&["google/flash", "openrouter/vendor/other"])
            ),
            names(&["local/gemma-4-12b", "claude/haiku"])
        );
        assert_eq!(
            without_marked_off(&models, &names(&[" local/gemma-4-12b "])),
            models[1..]
        );
        assert_eq!(
            without_marked_off(&models, &names(&["local/another", ""])),
            models
        );
    }
}
