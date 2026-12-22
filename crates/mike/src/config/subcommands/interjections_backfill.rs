use anyhow::Result;

use super::InterjectionsBackfillArgs;
use super::decisions::RecordingClient;
use crate::config::CliOverrides;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::steerer::correction_classifier;
use crate::steerer::fleet::interjection_backfill;

pub(super) async fn interjections_backfill(
    args: InterjectionsBackfillArgs,
    cli: CliOverrides,
) -> Result<()> {
    let persist = super::eval::connect(cli.clone(), args.execute).await?;
    if !args.execute {
        let tally = interjection_backfill::run(&persist, args.from, None).await?;
        println!(
            "interjections-backfill (dry run): {} interjections since {} to record and classify; --execute writes them with one model call each",
            tally.found, args.from
        );
        return Ok(());
    }
    let recording = RecordingClient::connect(cli, &persist).await?;
    let Some(decider) = Decider::with_mode(
        &recording.client,
        &persist,
        &recording.overlay,
        correction_classifier::POINT,
        DecisionMode::On,
    ) else {
        anyhow::bail!("interjections-backfill: the decision model could not be set up");
    };
    let done = interjection_backfill::run(&persist, args.from, Some(&decider)).await;
    drop(decider);
    recording.flush().await;
    let tally = done?;
    println!(
        "interjections-backfill (execute): {} interjections since {}, {} recorded, {} classified",
        tally.found, args.from, tally.recorded, tally.classified
    );
    Ok(())
}
