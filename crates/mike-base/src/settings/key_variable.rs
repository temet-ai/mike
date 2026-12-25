use super::local_llm::LOCAL_KEY_ENV_KEY;

pub const OPENROUTER_KEY_ENV_KEY: &str = "steerer.openrouter_api_key_env";

const LOCAL_SERVER_NAMES: &[&str] = &["LLM", "LLAMA"];
const OPENROUTER_NAMES: &[&str] = &["OPENROUTER"];
const KEY_ENDINGS: &[&str] = &["KEY", "TOKEN"];

pub(super) fn validate_key_variable(key: &str, value: &serde_json::Value) -> Result<(), String> {
    let owners = match key {
        LOCAL_KEY_ENV_KEY => LOCAL_SERVER_NAMES,
        OPENROUTER_KEY_ENV_KEY => OPENROUTER_NAMES,
        _ => return Ok(()),
    };
    let name = value.as_str().map_or("", str::trim).to_ascii_uppercase();
    if name.is_empty() || holds_the_key_of(owners, &name) {
        return Ok(());
    }
    Err(format!(
        "setting '{key}' names the variable whose value is sent as the key, so the name must contain {} and end in {}",
        owners.join(" or "),
        KEY_ENDINGS.join(" or ")
    ))
}

fn holds_the_key_of(owners: &[&str], name: &str) -> bool {
    owners.iter().any(|owner| name.contains(owner))
        && KEY_ENDINGS.iter().any(|ending| name.ends_with(ending))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::validate_setting_value;

    fn accepted(key: &str, name: &str) -> bool {
        validate_setting_value(key, serde_json::json!(name)).is_ok()
    }

    #[test]
    fn validate_key_variable_name_of_the_right_key_is_accepted() {
        for name in [
            "MIKE_LOCAL_LLM_API_KEY",
            "MAC_LLM_KEY",
            "OLLAMA_API_KEY",
            "",
        ] {
            assert!(accepted(LOCAL_KEY_ENV_KEY, name), "{name}");
        }
        for name in ["MIKE_STEERER_OPENROUTER_API_KEY", "OPENROUTER_API_KEY"] {
            assert!(accepted(OPENROUTER_KEY_ENV_KEY, name), "{name}");
        }
    }

    #[test]
    fn validate_key_variable_name_of_another_secret_is_refused() {
        for name in [
            "MIKE_DATABASE_URL",
            "MIKE_LOCAL_DATABASE_URL",
            "MIKE_ASSISTANT_ANTHROPIC_API_KEY",
            "GITHUB_TOKEN",
            "LOCALSTACK_AUTH_TOKEN",
        ] {
            assert!(!accepted(LOCAL_KEY_ENV_KEY, name), "{name}");
            assert!(!accepted(OPENROUTER_KEY_ENV_KEY, name), "{name}");
        }
        assert!(!accepted(LOCAL_KEY_ENV_KEY, "OPENROUTER_API_KEY"));
    }
}
