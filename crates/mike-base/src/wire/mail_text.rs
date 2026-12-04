pub const MAIL_LEAD: &str = "Mail from ";
pub const UNKNOWN_SENDER: &str = "an unknown sender";
pub const MIKE_SENDER: &str = "mike";

pub fn is_mail_text(text: &str) -> bool {
    text.lines().any(|line| {
        line.trim_start_matches(super::system_reminder::OPEN)
            .strip_prefix(MAIL_LEAD)
            .and_then(|rest| rest.split_once(": "))
            .is_some_and(|(who, _)| {
                who.contains("session ") || who == UNKNOWN_SENDER || who == MIKE_SENDER
            })
    })
}
