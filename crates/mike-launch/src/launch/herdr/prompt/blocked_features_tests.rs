use super::*;

const TRUST: &str = "Accessing workspace: /home/me/work\nIs this a project you created or one you trust?\n❯ 1. Yes, I trust this folder\n2. No, exit";

#[test]
fn numbers_give_the_dialog_with_its_own_words_the_most() {
    let found = numbers(TRUST);
    assert_eq!(found["opt/folder_trust/phrase"], 1.0);
    for (dialog, _, _) in dialogs() {
        let phrase = found[format!("opt/{dialog}/phrase")].as_f64();
        assert!(phrase.is_some_and(|share| share <= 1.0), "{dialog}");
        if *dialog != "folder_trust" {
            assert!(phrase.is_some_and(|share| share < 1.0), "{dialog}");
        }
    }
    assert_eq!(found["opt/unknown/none_without_a_choice"], 0.0);
}

#[test]
fn numbers_of_a_screen_that_asks_nothing_say_so() {
    let found = numbers("Compiling mike v0.9.0\nFinished in 3 s");
    assert_eq!(found["opt/unknown/none_without_a_choice"], 1.0);
}

#[test]
fn screen_key_is_the_same_for_one_dialog_in_another_folder() {
    let elsewhere = TRUST.replace("/home/me/work", "/srv/mike/12");
    assert_eq!(screen_key(TRUST), screen_key(&elsewhere));
    assert_ne!(
        screen_key(TRUST),
        screen_key("Select login method:\n1. Claude")
    );
}
