use std::sync::LazyLock;

use regex::Regex;

use super::Turn;
use crate::analysis::judge::jev::NextPrompt;
use crate::wire::genuine::PromptAuthor;

const APPROVES: &str = "thanks|thank you|ty|perfect|great|excellent|awesome|nice|lgtm|approved|well done|good (?:job|work)|i love it|love it|looks (?:good|great|right|perfect)|(?:that|this|it) (?:works|worked)|(?:thats|this is|its) (?:great|perfect|right|correct)";
const GOES_ON: &str = "yes please|yes|yep|yeah|sure|okay|ok|agreed|proceed|please do|do it|go ahead|go for it|sounds good";
const FILLS: &str = "please|now|and|so much|very much|a lot|man|claude";

const REJECTS: &str = r"^(?:no+[,.! ]+)?(?:(?:thats|that is|that|this is|this|its|it is|it)(?: still)? (?:wrong|broken|incorrect|not (?:right|correct|working|fixed|what i (?:asked|wanted|meant)))\b|(?:that|this|it)(?: still)? (?:doesnt|does not|didnt|did not|isnt|is not) (?:work|working|right|correct|fixed)\b|still (?:broken|wrong|failing|not (?:working|fixed|right))\b|not what i (?:asked|wanted|meant|said)\b|wrong[.! ]*$|you (?:missed|forgot|broke|ignored|misunderstood)\b|why (?:did|didnt|have|havent|are|arent|do|dont|would|wouldnt|cant|couldnt|were|werent) you\b|i (?:didnt|did not|never) (?:ask|asked|say|said)\b)";

fn pattern(text: &str) -> Regex {
    match Regex::new(text) {
        Ok(re) => re,
        Err(e) => panic!("invalid pattern for an outright reply {text:?}: {e}"),
    }
}

static ONLY_AGREES: LazyLock<Regex> =
    LazyLock::new(|| pattern(&format!("^(?:(?:{APPROVES}|{GOES_ON}|{FILLS})(?: |$))+$")));
static AN_APPROVAL: LazyLock<Regex> =
    LazyLock::new(|| pattern(&format!("(?:^| )(?:{APPROVES})(?: |$)")));
static A_GO: LazyLock<Regex> = LazyLock::new(|| pattern(&format!("(?:^| )(?:{GOES_ON})(?: |$)")));
static A_REJECTION: LazyLock<Regex> = LazyLock::new(|| pattern(REJECTS));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outright {
    Accepts,
    Rejects,
}

fn plain(text: &str) -> String {
    let text = text.to_lowercase().replace(['\'', '’', '‘', '`'], "");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn words(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn asks_something(answer: &str) -> bool {
    let last = answer.trim_end().rsplit("\n\n").next();
    last.is_some_and(|last| last.contains('?'))
}

pub fn says(message: &str, answer: &str) -> Option<Outright> {
    let message = plain(message);
    if A_REJECTION.is_match(&message) {
        return Some(Outright::Rejects);
    }
    let words = words(&message);
    let agrees = !message.contains('?') && ONLY_AGREES.is_match(&words);
    let means_it =
        AN_APPROVAL.is_match(&words) || (A_GO.is_match(&words) && asks_something(answer));
    (agrees && means_it).then_some(Outright::Accepts)
}

pub struct Said {
    pub next: NextPrompt,
    pub outright: Outright,
    pub message_turn_id: i64,
}

pub fn said_about(turn: &Turn) -> Option<Said> {
    let facts = turn.facts();
    let exchange = turn.evidence.exchange.as_ref()?;
    let answer = facts
        .closing
        .final_answer()
        .filter(|_| !facts.stop.aborted)?;
    let is_about_this_turn = exchange.message_author() == Some(PromptAuthor::Person)
        && exchange.later_turns == 0
        && !exchange.is_open
        && !exchange.may_overlap
        && !exchange.reply_is_elsewhere;
    let next = facts.next_prompt().filter(|_| is_about_this_turn)?;
    Some(Said {
        outright: says(&next.text, answer)?,
        message_turn_id: exchange.message_turn_id?,
        next,
    })
}

#[cfg(test)]
#[path = "said_outright_tests.rs"]
mod tests;
