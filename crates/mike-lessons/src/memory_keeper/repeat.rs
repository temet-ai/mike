use super::block::{card_text, short_hash, thread_line};
use super::resolve::{MIN_SCORE, Pick, Resolution};
use super::snapshot::{ProjectThreads, ThreadEntry};
use super::supply::SupplyRequest;
use crate::lesson_cache::supply_hold::{Item, Mark, Standing};

#[cfg(test)]
#[path = "supply_hold_tests.rs"]
mod supply_hold_tests;

pub struct Gated {
    pub resolution: Resolution,
    pub current: bool,
}

struct Offer {
    item: Item,
    mark: Mark,
}

fn offer(item: Item, entry: &ThreadEntry, text: &str) -> Offer {
    Offer {
        item,
        mark: Mark {
            number: entry.log.latest_ord,
            text: Some(short_hash(text)),
        },
    }
}

fn card_offer(entry: &ThreadEntry, request: &SupplyRequest<'_>) -> Offer {
    let text = card_text(entry, request.now);
    offer(Item::Card(entry.thread_id), entry, text)
}

fn line_offer(entry: &ThreadEntry) -> Offer {
    offer(Item::CardLine(entry.thread_id), entry, &thread_line(entry))
}

fn standing(offer: &Offer, entry: &ThreadEntry, request: &SupplyRequest<'_>) -> Standing {
    let written_here = !entry.log.has_news_for(request.session, None);
    if written_here {
        return Standing::Held;
    }
    request.supplies.standing(offer.item, |supplied| {
        let newer = entry.log.latest_ord.is_none()
            || entry
                .log
                .has_news_for(request.session, supplied.mark.number);
        newer && supplied.mark.text != offer.mark.text
    })
}

fn card_standing(entry: &ThreadEntry, request: &SupplyRequest<'_>) -> Standing {
    standing(&card_offer(entry, request), entry, request)
}

fn line_standing(entry: &ThreadEntry, request: &SupplyRequest<'_>) -> Standing {
    card_standing(entry, request).stricter(standing(&line_offer(entry), entry, request))
}

fn offered_again(pick: &Pick, standing: Standing) -> Option<Pick> {
    let factor = standing.factor()?;
    let score = pick.score * factor;
    (factor >= 1.0 || score >= MIN_SCORE).then(|| Pick {
        score,
        ..pick.clone()
    })
}

fn passed(
    project: &ProjectThreads,
    pick: &Pick,
    standing: impl FnOnce(&ThreadEntry) -> Standing,
) -> Option<Pick> {
    let standing = project.entry(&pick.slug).map_or(Standing::Fresh, standing);
    offered_again(pick, standing)
}

pub fn gate(
    project: &ProjectThreads,
    request: &SupplyRequest<'_>,
    resolution: Resolution,
) -> Gated {
    let open = match &resolution {
        Resolution::One(pick) => {
            passed(project, pick, |entry| card_standing(entry, request)).map(Resolution::One)
        }
        Resolution::Several(picks) => {
            let open: Vec<Pick> = picks
                .iter()
                .filter_map(|pick| passed(project, pick, |entry| line_standing(entry, request)))
                .collect();
            (!open.is_empty()).then_some(Resolution::Several(open))
        }
        Resolution::None => Some(Resolution::None),
    };
    let current = open.is_none();
    Gated {
        resolution: open.unwrap_or(resolution),
        current,
    }
}

pub fn delivered(
    project: &ProjectThreads,
    request: &SupplyRequest<'_>,
    resolution: &Resolution,
) -> Vec<(Item, Mark)> {
    let offers: Vec<Offer> = match resolution {
        Resolution::One(pick) => project
            .entry(&pick.slug)
            .map(|entry| card_offer(entry, request))
            .into_iter()
            .collect(),
        Resolution::Several(picks) => picks
            .iter()
            .filter_map(|pick| project.entry(&pick.slug))
            .map(line_offer)
            .collect(),
        Resolution::None => Vec::new(),
    };
    offers
        .into_iter()
        .map(|offer| (offer.item, offer.mark))
        .collect()
}
