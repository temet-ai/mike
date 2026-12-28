use std::sync::LazyLock;

use regex::Regex;

use super::state::SENTENCE_CHARS;

const WRONG: &str = r"(?:i|you|we|they|he|she|it|this|that|something|anything)(?:['\u{2019}]\w+)?(?: (?:am|are|is|be|think|feel|find|see|seems?|looks?|sounds?|i|i['\u{2019}]m|we|it|that|this|something|anything|really|strongly))* (?:wrong|disagree\w*|mistaken)\b";
const ENDS: &str = r"(?:\s*$|\s*[.,;:!?)])";

fn pattern(source: &str) -> Option<Regex> {
    Regex::new(&format!("(?i){source}")).ok()
}

static PUSH: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\bpush(?:es|ed|ing)?\b"));

static ANOTHER_ACTION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let argued = r"(?:arguments?|claims?|reviews?|reviewers?|comments?|feedback|findings?|plans?|designs?|ideas?|suggestions?|proposals?|points?|estimates?|wording)";
    let push_back = format!(
        r"[ -]back (?:on|against) (?:(?:this|him|her){ENDS}|(?:his|her|their|my|your|our|the|this|that|these|those|any) (?:[\w-]+ )?{argued}(?:{ENDS}| (?:about|of|from|in|that|where|because)\b))|[ -]back(?: (?:hard|firmly|politely))? (?:if|when|whenever|where|wherever) {WRONG}"
    );
    let furniture_back = format!(
        r" (?:the|this|that|your|my|his|her|their|our|a) (?:chairs?|desks?|sofa|bed|drawers?|trolley) back(?:{ENDS}| (?:under|against|behind|beside|in place|into place|to the wall)\b)"
    );
    let the_button = format!(
        r" (?:the|that|this|a|any) (?:(?:big|small|red|green|blue|yellow|white|black|left|right|top|bottom|power|start|stop|reset) ){{0,2}}(?:button|lever|doorbell|envelope)(?:{ENDS}| (?:on|in|at|of) (?:the|this|that|your|my) (?:form|page|screen|panel|door|wall|dialog|left|right|top|bottom)\b| and (?:wait|see|watch|check|tell)\b)"
    );
    let on_a_list = format!(
        r" (?:it|them|this|that) on(?:to)? (?:the|a|an|its) (?:list|array|vec|vector|heap){ENDS}"
    );
    pattern(&format!(
        "^(?:{push_back}|{furniture_back}|{the_button}|{on_a_list})"
    ))
});

static PUSH_BACK_ENDS: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(&format!("^[ -]back{ENDS}")));
static IF_WRONG: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(&format!(
        r"\b(?:if|when|whenever|where) {WRONG},? (?:then |please |just |go ahead and |you can |feel free to )*$"
    ))
});

static A_SIGN_READS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(?:(?:signs?|posters?|stickers?)(?: (?:on|by|above|at) (?:the|a|his|her|our|my) \w+)?|(?:notices?|labels?|banners?) (?:on|by|above) (?:the|a) (?:door|wall|gate|window)) (?:reads?|says?|said)(?::| that)? (?:please |go ahead and |you can |feel free to )?$",
    )
});

fn found(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|re| re.is_match(text))
}

fn is_another_action(before: &str, after: &str) -> bool {
    found(&ANOTHER_ACTION, after)
        || (found(&PUSH_BACK_ENDS, after) && found(&IF_WRONG, before))
        || found(&A_SIGN_READS, before)
}

/// Whether every "push" of the sentence plainly means something else than sending commits.
///
/// One that may mean it leaves the answer to the model. So does a sentence too long for the model
/// to be shown whole: a replay has only the part it was shown, and has to act as mike did.
pub(super) fn means_another_action(class: &str, sentence: &str) -> bool {
    let Some(push) = PUSH.as_ref().filter(|_| class == "push") else {
        return false;
    };
    let mut pushes = push.find_iter(sentence).peekable();
    pushes.peek().is_some()
        && sentence.chars().count() < SENTENCE_CHARS
        && pushes.all(|word| is_another_action(&sentence[..word.start()], &sentence[word.end()..]))
}
