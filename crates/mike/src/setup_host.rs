use mike_setup::doctor::JobFacts;
use mike_setup::host::Host;

use crate::config::ProxyConfig;
use crate::lessons_settings::LessonRelationsConfig;
use crate::scheduled_jobs::{JOBS, Presence, locate};

pub struct MikeHost;

impl Host for MikeHost {
    fn embeds_web_ui(&self) -> bool {
        crate::spa::embedded_in_binary()
    }

    fn scheduled_jobs(&self) -> JobFacts {
        jobs()
    }

    fn lesson_relations_enabled(&self, config: &ProxyConfig) -> bool {
        config.sections.get::<LessonRelationsConfig>().enabled
    }
}

fn jobs() -> JobFacts {
    let mut facts = JobFacts {
        runnable: 0,
        missing: Vec::new(),
        needs_checkout: Vec::new(),
    };
    for job in JOBS.iter() {
        match locate(job).presence {
            Presence::Present => facts.runnable += 1,
            Presence::Missing => facts.missing.push(job.name),
            Presence::NeedsCheckout => facts.needs_checkout.push(job.name),
        }
    }
    facts
}
