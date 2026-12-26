use anyhow::Result;

use super::InterjectionsBackfillArgs;
use crate::config::CliOverrides;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::steerer::correction_classifier;
use crate::steerer::fleet::interjection_backfill;

pub(super) async fn interjections_backfill(
    args: InterjectionsBackfillArgs,
    cli: CliOverrides,
) -> Result<()> {
    let persist = super::eval::connect(cli, args.execute).await?;
    if !args.execute {
        let tally = interjection_backfill::run(&persist, args.from, None).await?;
        println!(
            "interjections-backfill (dry run): {} interjections since {} to record and classify; --execute writes them with one model call each",
            tally.found, args.from
        );
        return Ok(());
    }
    let overlay = super::decisions::overlay(&persist).await?;
    let decider = Decider::with_mode(
        &persist,
        &overlay,
        correction_classifier::POINT,
        DecisionMode::On,
    );
    let tally = interjection_backfill::run(&persist, args.from, Some(&decider)).await?;
    println!(
        "interjections-backfill (execute): {} interjections since {}, {} recorded, {} classified",
        tally.found, args.from, tally.recorded, tally.classified
    );
    Ok(())
}
