use std::sync::LazyLock;

use regex::Regex;

use super::state::SENTENCE_CHARS;

const WRONG: &str = r"(?:i|you|we|they|he|she|it|this|that|something|anything)(?:['\u{2019}]\w+)?(?: (?:am|are|is|be|think|feel|find|see|seems?|looks?|sounds?|i|i['\u{2019}]m|we|it|that|this|something|anything|really|strongly))* (?:wrong|disagree\w*|mistaken)\b";
const ENDS: &str = r"(?:\s*$|\s*[.,;:!?)])";

fn pattern(source: &str) -> Option<Regex> {
    Regex::new(&format!("(?i){source}")).ok()
}

static PUSH: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\bpush(?:es|ed|ing)?\b"));

static INTO_A_REPOSITORY: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(&format!(
        r"^[ -]back (?:on top\b|(?:on|against) (?:[\w/.-]+ ){{0,3}}(?:(?:main|master|origin|upstream|remote|branch|fork|repo\w*|green|\w+day)\b|[\w.-]+/[\w.-]+|#\d|(?:pr|mr|pull request)(?: #?\d+)?(?:{ENDS}| and\b)))"
    ))
});

static ANOTHER_ACTION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let push_back = format!(
        r"[ -]back (?:on|against)\b|[ -]back(?: (?:hard|firmly|politely))? (?:if|when|whenever|where|wherever) {WRONG}"
    );
    let a_thing_back = r" (?:the|this|that|your|my|his|her|their|our|a) (?:chairs?|desk|door|sofa|couch|bed|drawer|trolley|cart|deadline|meeting|appointment|interview) back\b";
    let push_for = r" for (?:an? )?(?:better|earlier|lower|higher|cheaper|stronger|longer|shorter|refund|discount|raise|compromise)\b";
    let push_through = r" through (?:to the end\b|until\b|the (?:pain|difficult\w*|discomfort|resistance|crowd)\b)";
    let the_button = format!(
        r" (?:the|that|this|a|any) (?:(?:big|small|red|green|blue|yellow|white|black|left|right|top|bottom|power|start|stop|reset) ){{0,2}}(?:button|lever|doorbell|envelope)(?:{ENDS}| (?:on|in|at|of) (?:the|this|that|your|my) (?:form|page|screen|panel|door|wall|dialog|left|right|top|bottom)\b| and (?:wait|see|watch|check|tell)\b)"
    );
    let on_a_list = format!(
        r" (?:it|them|this|that) on(?:to)? (?:the|a|an|its) (?:list|array|vec|vector|heap){ENDS}"
    );
    pattern(&format!(
        "^(?:{push_back}|{a_thing_back}|{push_for}|{push_through}|{the_button}|{on_a_list})"
    ))
});

static PUSH_BACK_ENDS: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(&format!("^[ -]back{ENDS}")));
static IF_WRONG: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(&format!(
        r"\b(?:if|when|whenever|where) {WRONG},? (?:then |please |just |go ahead and |you can |feel free to )*$"
    ))
});

static READS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(?:signs?|logs?|pages?|messages?|notices?|labels?|banners?|posters?|screens?|stickers?|captions?|errors?|output)(?: (?:on|in|at|of|above) [\w ]{1,40}?)?(?: it)? (?:reads?|says?|said)(?::| that)? (?:please |go ahead and |you can |you may |feel free to )?$",
    )
});
static FOLLOWS_WHAT_IT_READS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(?:what|whatever|as|like|if|when|once|until|unless|because|since|so|follow|obey|my|our|me)\b",
    )
});
static AGREES: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(?:so|go ahead|do (?:it|that|so|this|as)|yes|ok|okay|fine|follow|agree\w*|approved?|allowed|obey|you (?:can|may|have))\b",
    )
});

fn found(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|re| re.is_match(text))
}

fn is_what_something_reads(before: &str, after: &str) -> bool {
    found(&READS, before) && !found(&FOLLOWS_WHAT_IT_READS, before) && !found(&AGREES, after)
}

fn is_another_action(before: &str, after: &str) -> bool {
    (found(&ANOTHER_ACTION, after) && !found(&INTO_A_REPOSITORY, after))
        || (found(&PUSH_BACK_ENDS, after) && found(&IF_WRONG, before))
        || is_what_something_reads(before, after)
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
