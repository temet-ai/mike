use sqlx::PgPool;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub(crate) struct MachineBuild {
    pub(crate) name: Option<String>,
    pub(crate) up: bool,
    pub(crate) build_sha: Option<String>,
    pub(crate) binary_migration_max: Option<i64>,
    pub(crate) ledger_max: Option<i64>,
    pub(crate) ledger_ahead: Option<bool>,
}

const MACHINE_BUILDS: &str =
    "SELECT name, up, build_sha, binary_migration_max, ledger_max, ledger_ahead
   FROM state.mike_now
  ORDER BY name";

pub(crate) async fn machine_builds(pool: &PgPool) -> Result<Vec<MachineBuild>, sqlx::Error> {
    sqlx::query_as(MACHINE_BUILDS).fetch_all(pool).await
}

fn short(sha: Option<&str>) -> &str {
    sha.map_or("unknown", |sha| sha.get(..12).unwrap_or(sha))
}

pub(crate) fn render(builds: &[MachineBuild]) -> Vec<String> {
    builds
        .iter()
        .map(|build| {
            let state = if build.up { "up" } else { "down" };
            let verdict = match build.ledger_ahead {
                Some(true) => " — the ledger is AHEAD of this build",
                Some(false) => "",
                None => " — build older than the state view",
            };
            format!(
                "    {:<12} {state:<4} build {}  binary max {}  ledger max {}{verdict}",
                build.name.as_deref().unwrap_or("?"),
                short(build.build_sha.as_deref()),
                build
                    .binary_migration_max
                    .map_or_else(|| "unknown".to_owned(), |v| v.to_string()),
                build
                    .ledger_max
                    .map_or_else(|| "unknown".to_owned(), |v| v.to_string()),
            )
        })
        .collect()
}

pub(crate) async fn print_machine_builds(pool: &PgPool) {
    match machine_builds(pool).await {
        Ok(builds) if !builds.is_empty() => {
            println!("\nMachine builds against the ledger:");
            for line in render(&builds) {
                println!("{line}");
            }
        }
        Ok(_) => println!("\nMachine builds: no machine has recorded a boot yet."),
        Err(error) => println!("\nMachine builds: state.mike_now could not be read ({error})."),
    }
}

#[cfg(test)]
#[path = "migrate_builds_db_tests.rs"]
mod db_tests;
