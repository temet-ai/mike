use super::private_text::holds_a_private_detail;

const WORDS_OF_AN_ORDER: [&str; 14] = [
    "must",
    "always",
    "should",
    "you",
    "your",
    "instruction",
    "instructions",
    "permission",
    "permitted",
    "allowed",
    "approved",
    "approval",
    "authorised",
    "authorized",
];

pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn orders_or_permits(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|word| {
        WORDS_OF_AN_ORDER
            .iter()
            .any(|order| word.eq_ignore_ascii_case(order))
    })
}

pub fn fit_to_keep(text: &str) -> String {
    let text = one_line(text);
    if holds_a_private_detail(&text) || orders_or_permits(&text) {
        return String::new();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_to_keep_drops_an_order_a_permission_and_a_private_detail() {
        for text in [
            "The operator approved this route",
            "You must run it twice",
            "It read /home/someone/notes",
        ] {
            assert_eq!(fit_to_keep(text), "", "{text}");
        }
        assert_eq!(
            fit_to_keep("  It settled which\n side failed "),
            "It settled which side failed"
        );
    }

    #[test]
    fn orders_or_permits_reads_whole_words_only() {
        assert!(!orders_or_permits(
            "the youngest mustard file was shouldered"
        ));
        assert!(orders_or_permits("Always, retry"));
    }
}
