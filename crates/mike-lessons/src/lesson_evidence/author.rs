use crate::lesson_evidence::reviews;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::changes::Cause;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub const AUDIENCES: [&str; 2] = ["operator", "any"];
const AUDIENCE_LINE: &str = "audience:";
const SAID_BY_THE_AUTHOR: &str = "the author said who it is for";
const NOT_AN_AUDIENCE: &str = "`audience` must be operator or any, as a field or as the last line of the text (`audience: any`)";
const TWO_AUDIENCES: &str =
    "the `audience` field and the last line of the text name different ones";

pub fn known_audience(raw: &str) -> Option<&'static str> {
    AUDIENCES.into_iter().find(|known| *known == raw.trim())
}

fn last_line(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_end();
    let (rest, last) = text.rsplit_once('\n').unwrap_or(("", text));
    Some((rest.trim_end(), last.trim().strip_prefix(AUDIENCE_LINE)?))
}

pub fn take_audience(
    text: &str,
    field: Option<&str>,
) -> Result<(String, Option<&'static str>), &'static str> {
    let known = |raw: &str| known_audience(raw).ok_or(NOT_AN_AUDIENCE);
    let field = field.map(known).transpose()?;
    let Some((rest, raw)) = last_line(text) else {
        return Ok((text.to_owned(), field));
    };
    let line = known(raw)?;
    if field.is_some_and(|field| field != line) {
        return Err(TWO_AUDIENCES);
    }
    Ok((rest.to_owned(), Some(line)))
}

pub async fn keep_audience(
    persist: &PersistHandle,
    lesson_id: i64,
    audience: Option<&'static str>,
    session: Option<i64>,
) -> Option<String> {
    let audience = audience?;
    let cause = Cause::of(SAID_BY_THE_AUTHOR, None);
    let kept = persist
        .lessons()
        .set_lesson_audience(lesson_id, audience, &cause)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, lesson_id, "the audience an author gave could not be kept");
            false
        });
    if !kept {
        return Some(format!("The audience {audience} could not be kept."));
    }
    if session.is_some() {
        reviews::audience_stated(persist, lesson_id, audience).await;
    }
    Some(format!("Its audience is {audience}, as you said."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn take_audience_reads_only_the_exact_last_line_and_takes_it_out_of_the_rule() {
        let rule = "Push from the main checkout.";
        let with = |line: &str| take_audience(&format!("{rule}\n{line}\n"), None);
        assert_eq!(with("audience: any"), Ok((rule.to_owned(), Some("any"))));
        assert_eq!(
            with("audience:operator"),
            Ok((rule.to_owned(), Some("operator")))
        );
        let inside = "Say the audience: any is fine.\nThen stop.";
        assert_eq!(take_audience(inside, None), Ok((inside.to_owned(), None)));
        assert_eq!(take_audience(rule, None), Ok((rule.to_owned(), None)));
    }

    #[test]
    fn take_audience_refuses_another_value_and_two_that_differ_and_never_guesses() {
        assert_eq!(
            take_audience("Rule.\naudience: everyone", None),
            Err(NOT_AN_AUDIENCE)
        );
        assert_eq!(take_audience("Rule.", Some("Any")), Err(NOT_AN_AUDIENCE));
        assert_eq!(
            take_audience("Rule.\naudience: any", Some("operator")),
            Err(TWO_AUDIENCES)
        );
        assert_eq!(
            take_audience("Rule.", Some("any")),
            Ok(("Rule.".to_owned(), Some("any")))
        );
        assert_eq!(
            take_audience("audience: any", None),
            Ok((String::new(), Some("any")))
        );
    }
}
