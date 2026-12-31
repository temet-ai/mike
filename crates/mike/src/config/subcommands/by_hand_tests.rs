use clap::Parser;

use super::job_of;
use crate::cli::Command;

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

fn job(args: &[&str]) -> anyhow::Result<Option<&'static str>> {
    let cli = Cli::try_parse_from(std::iter::once(&"mike").chain(args))?;
    let Command::Config(command) = cli.command else {
        anyhow::bail!("{args:?} is not a config command");
    };
    Ok(job_of(&command))
}

#[test]
fn a_command_run_as_its_job_runs_it_names_the_job() -> anyhow::Result<()> {
    for (args, named) in [
        (&["learning", "promote"][..], Some("learning_promote")),
        (&["learning", "promote", "--dry-run"], None),
        (
            &["learning-audit", "--weekly", "--sync"],
            Some("learning_audit"),
        ),
        (&["learning-audit", "--weekly", "--output", "/tmp/x"], None),
        (&["learning-audit"], None),
        (&["detect-lesson-relations"], Some("lesson_relations")),
        (&["detect-lesson-relations", "--dry-run"], None),
        (&["detect-lesson-relations", "--project", "x"], None),
        (&["decisions", "loop", "--force"], Some("decisions_loop")),
        (&["decisions", "train"], Some("decision_model")),
        (&["migrate-check"], None),
    ] {
        assert_eq!(job(args)?, named, "{args:?}");
    }
    Ok(())
}
