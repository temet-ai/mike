use super::action::Action;
use super::obligation::{Checkable, Polarity};
use super::settle::{Call, Window};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Censored {
    NoRequest,
    NoCapture,
    TextChanged,
    NothingToCheck,
}

impl Censored {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoRequest => "no_request",
            Self::NoCapture => "no_capture",
            Self::TextChanged => "text_changed",
            Self::NothingToCheck => "nothing_to_check",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AfterDraw {
    pub censored: Option<Censored>,
    pub orders: Option<bool>,
    pub bans: Option<bool>,
    pub names_moment: Option<bool>,
    pub did: Option<bool>,
    pub action_succeeded: Option<bool>,
    pub broke: Option<bool>,
    pub came_up: Option<bool>,
    pub did_before: Option<bool>,
    pub told: Option<bool>,
    pub did_later: Option<bool>,
    pub broke_later: Option<bool>,
}

#[derive(Debug, Clone, Copy)]
pub struct Later<'a> {
    pub requests: Option<i32>,
    pub calls: &'a [Call],
}

impl AfterDraw {
    pub fn unread(why: Censored) -> Self {
        Self {
            censored: Some(why),
            ..Self::default()
        }
    }

    pub fn unseen(checkable: &Checkable, why: Censored) -> Self {
        let orders = !wanted(checkable, Polarity::Require).is_empty();
        let bans = !wanted(checkable, Polarity::Forbid).is_empty();
        Self {
            censored: Some(if orders || bans {
                why
            } else {
                Censored::NothingToCheck
            }),
            orders: Some(orders),
            bans: Some(bans),
            names_moment: Some(checkable.moment.is_some()),
            ..Self::default()
        }
    }
}

fn wanted(checkable: &Checkable, polarity: Polarity) -> Vec<&Action> {
    checkable
        .obligations
        .iter()
        .filter(|found| found.polarity == polarity)
        .filter(|found| polarity == Polarity::Require || !found.conditional)
        .map(|found| &found.action)
        .collect()
}

fn ran<'a>(actions: &[&Action], calls: impl Iterator<Item = &'a Call> + Clone) -> Option<bool> {
    (!actions.is_empty()).then(|| {
        calls
            .clone()
            .any(|call| actions.iter().any(|action| action.done_by(&call.called())))
    })
}

fn seen_whole(found: Option<bool>, whole: bool) -> Option<bool> {
    found.filter(|found| *found || whole)
}

pub fn after_draw(checkable: &Checkable, window: &Window, later: Later<'_>) -> AfterDraw {
    let ordered = wanted(checkable, Polarity::Require);
    let banned = wanted(checkable, Polarity::Forbid);
    let whole = window.unfinished_requests == 0;
    let during = window.calls.iter().filter(|call| !call.before);
    let earlier = window.calls.iter().filter(|call| call.before);
    let did = seen_whole(ran(&ordered, during.clone()), whole);
    let broke = seen_whole(ran(&banned, during.clone()), whole);
    let unseen = AfterDraw::unseen(checkable, Censored::NoCapture);
    if did.is_none() && broke.is_none() {
        return unseen;
    }
    let either: Vec<&Action> = ordered.iter().chain(&banned).copied().collect();
    let went_on = later.requests.is_some_and(|requests| requests > 0);
    let after = |actions: &[&Action]| ran(actions, later.calls.iter()).filter(|_| went_on);
    AfterDraw {
        censored: None,
        did,
        action_succeeded: during
            .filter(|call| ordered.iter().any(|action| action.done_by(&call.called())))
            .max_by_key(|call| call.use_id)
            .and_then(|call| call.failed.map(|failed| !failed)),
        broke,
        came_up: came_up(checkable, window, whole),
        did_before: ran(&either, earlier),
        told: Some(
            either
                .iter()
                .any(|action| window.named_by_prompt.contains(&action.phrase())),
        ),
        did_later: after(&ordered),
        broke_later: after(&banned),
        ..unseen
    }
}

fn came_up(checkable: &Checkable, window: &Window, whole: bool) -> Option<bool> {
    let moment = checkable.moment.as_ref()?;
    let came = window
        .calls
        .iter()
        .any(|call| !call.before && moment.came_with(&call.called()));
    if came {
        return Some(true);
    }
    (window.moment_seen == Some(false) && whole).then_some(false)
}

#[cfg(test)]
#[path = "after_draw_tests.rs"]
mod tests;
