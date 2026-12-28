use super::{Held, Inner, MOST_DEEP, MOST_HELD};
use crate::dossier::turn_receipts::steps::steps;

fn of_quoted(text: &str) -> Option<(Vec<Inner>, usize)> {
    let text: Vec<char> = text.chars().collect();
    Held::default().up_to(&text, 0, (Some('"'), MOST_DEEP))
}

fn command(text: &str) -> Inner {
    Inner::Command(text.to_owned())
}

#[test]
fn a_quoted_text_gives_each_command_it_runs_and_where_it_closes() {
    for (text, found) in [
        ("plain $HOME ${x}\"", vec![]),
        ("at $(date +%s)\"", vec![command("date +%s")]),
        ("`git push`\"", vec![command("git push")]),
        ("$(a) and $(b)\"", vec![command("a"), command("b")]),
        ("${x:-$(git push)}\"", vec![command("git push")]),
        ("$(grep \"a )b\" x)\"", vec![command("grep \"a )b\" x")]),
        ("$(echo ')' && (ls))\"", vec![command("echo ')' && (ls)")]),
        (
            "$(echo \"$(git push)\")\"",
            vec![command("echo \"$(git push)\"")],
        ),
        ("\\$(git push) \\`ls\\`\"", vec![]),
    ] {
        assert_eq!(of_quoted(text), Some((found, text.len() - 1)), "{text}");
    }
    assert_eq!(of_quoted("$(git push)"), None, "the quote stays open");
}

#[test]
fn a_sum_runs_only_the_commands_inside_it() {
    assert_eq!(of_quoted("$((i + 1))\""), Some((vec![], 10)));
    let counted = "$(( $(wc -l < x) + 1 ))\"";
    let found = of_quoted(counted).map(|(found, _)| found);
    assert_eq!(found, Some(vec![command("wc -l < x")]));
    let two_shells = "$((cd x; git push); (ls))\"";
    let found = of_quoted(two_shells).map(|(found, _)| found);
    assert_eq!(found, Some(vec![command("(cd x; git push); (ls)")]));
}

#[test]
fn a_command_whose_end_is_uncertain_is_left_unread() {
    for text in [
        "$(case $x in a) git push;; esac)\"",
        "$(ls # it ends here )\n git push)\"",
        "$(echo `date`)\"",
        "$(git push\"",
        "`echo \\`date\\``\"",
    ] {
        let found = of_quoted(text).map(|(found, _)| found);
        assert!(
            found.is_some_and(|found| found.contains(&Inner::Unread)),
            "{text}"
        );
    }
}

#[test]
fn a_document_runs_its_commands_and_keeps_its_quotes_as_text() {
    let body: Vec<char> = "it's \"fine\"\n$(git push)\n\\$(ls)\n".chars().collect();
    let found = Held::default().up_to(&body, 0, (None, MOST_DEEP));
    let found = found.map(|(found, _)| found);
    assert_eq!(found, Some(vec![command("git push")]));
}

fn run_by_the_first_step(command: &str) -> Vec<String> {
    steps(command)
        .unwrap_or_default()
        .iter()
        .take(1)
        .flat_map(|step| step.all_within())
        .map(|inner| inner.words.join(" "))
        .collect()
}

#[test]
fn commands_nested_deeper_than_the_limit_are_left_unread() {
    let nested = |levels: usize| {
        let (opens, closes) = ("\"$(echo ".repeat(levels), ")\"".repeat(levels));
        run_by_the_first_step(&format!("echo {opens}x{closes}"))
    };
    assert_eq!(nested(3), ["echo _", "echo _", "echo x"]);
    for levels in [MOST_DEEP + 1, 5_000] {
        assert!(nested(levels).contains(&"$(".to_owned()), "{levels}");
    }
}

#[test]
fn text_that_opens_far_more_than_it_closes_is_left_unread() {
    for opens in ["$(", "\\\"$(", "$((", "$(echo '", "`$("] {
        let command = format!("echo \"{}\"", opens.repeat(5_001));
        let found = steps(&command);
        let is_open = found.is_none() || run_by_the_first_step(&command).contains(&"$(".to_owned());
        assert!(is_open, "{opens}");
    }
}

#[test]
fn commands_past_the_most_that_are_held_are_each_left_unread_once() {
    let more = 50;
    let command = format!("echo {}", "\"$(ls)\" ".repeat(MOST_HELD + more));
    let found = run_by_the_first_step(&command);
    let unread = found.iter().filter(|one| *one == "$(").count();
    assert_eq!((found.len(), unread), (MOST_HELD + more, more));
}

#[test]
fn letters_that_look_like_a_mark_are_not_taken_for_one() {
    assert_eq!(run_by_the_first_step("echo \u{E000} \"$(ls)\""), ["ls"]);
}
