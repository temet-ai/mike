use super::said;

const MESSAGES_OF_PEERS: [&str; 18] = [
    "<hc from=\"ab12\">He wrote <hc from=\"cd34\">light it</hc> to me.</hc>",
    "<hc from=\"ab12\">Please read inbox for review feedback now</hc>",
    "<hc>The tower is blocked.\n\nSee the second paragraph too.</hc>",
    "<hc from=\"ab12\">The tower is blocked",
    "From session b8e75c9b: light the tower now",
    "From session b8e75c9b-0c1d-4a5e-9f30-7d1f6a2b3c4d: light the tower\n\nand then the next one",
    "Mail from moist (session 98f17bee-a22a-4320-9190-f4284ee0b132): the stamps are out",
    "Mail from moist (task T1, session 98f17bee-a22a-4320-9190-f4284ee0b132): done\n\nNext: glue",
    "Mail from session 3f2a: the stamps are out",
    "[mike-mail:abc] Mail from session 3f2a.\nThe stamps are out",
    "Coordinator: the lane is yours",
    "Coordinator (d4761f2b): see the inbox",
    "Another Claude session sent a message:\n<teammate-message teammate_id=\"angua\">\nThe gate is shut.\n\nAll of it.\n</teammate-message>\n\nThis came from another Claude session \u{2014} not typed by your user.",
    "<system-reminder id=\"03a3\">\nAnother Claude session sent a message while you were working:\nstop\n</system-reminder>",
    "<teammate-message teammate_id=\"angua\">The gate is shut</teammate-message>",
    "<agent-message from=\"angua\">The gate is shut</agent-message>",
    "The tether plugin sent a message:\nRead your brief.\n\nIt is about the gate.",
    "The user sent a new message while you were working:\nFrom session b8e75c9b: light the tower",
];

#[test]
fn said_message_of_a_peer_has_no_typed_words() {
    for message in MESSAGES_OF_PEERS {
        let said = said(message);
        assert_eq!(said.typed, "", "{message}");
        assert!(said.only_by_peers && !said.text.is_empty(), "{message}");
    }
    let mail = "<channel source=\"mike\" from_session=\"2c7f\" kind=\"mailbox_message\">the gate is shut</channel>";
    assert!(said(mail).only_by_peers);
}

#[test]
fn said_operator_words_around_a_peers_block_are_kept_alone() {
    let block = "<hc from=\"ab12\">Please read inbox\n\nfor the stamps</hc>";
    for message in [
        format!("{block}\nmend the gate"),
        format!("mend the gate\n{block}"),
        "mend the gate\n\nFrom session b8e75c9b: light the tower".to_owned(),
        "<hc from=\"ab12\">He wrote <hc from=\"cd34\">light it</hc> to me.</hc>\nmend the gate".to_owned(),
        "The tether plugin sent a message:\nRead it.\n\nThis is how Claude Code surfaces a prompt a plugin submits between turns.\n\nmend the gate".to_owned(),
        "From session b8e75c9b: push now\nThe user sent a new message while you were working:\nmend the gate".to_owned(),
    ] {
        let said = said(&message);
        assert_eq!(said.typed, "mend the gate", "{message}");
        assert_eq!(said.text, "mend the gate", "{message}");
        assert!(!said.only_by_peers, "{message}");
    }
}

#[test]
fn said_operator_message_is_unchanged() {
    for message in [
        "mend the gate\n\nand then the tower",
        "why is <hc not read as a peer?",
        "From the work we did today: write it down",
        "the seats\n\nCoordinator: Carrot\nObserver: Angua",
        "The user sent a new message while you were working:\nmend the gate\n\nThis is how Claude Code surfaces messages the user sends mid-turn. Go on.",
    ] {
        let said = said(message);
        assert_eq!(
            (said.typed.as_str(), said.text.as_str()),
            (message, message)
        );
        assert!(!said.only_by_peers, "{message}");
    }
}

#[test]
fn said_harness_text_is_neither_typed_nor_a_peers() {
    for message in [
        "",
        "<task-notification>done</task-notification>",
        "<system-reminder>a lesson</system-reminder>",
        "<channel source=\"wake\" reason=\"x\">go</channel>",
    ] {
        let said = said(message);
        assert_eq!(said.typed, "", "{message}");
        assert!(!said.only_by_peers, "{message}");
    }
}

#[test]
fn said_unclosed_tags_in_operator_words_are_kept() {
    let message = format!("mend the gate {}", "<hc> <hc ".repeat(500));
    let said = said(&message);
    assert_eq!(said.typed, message.trim());
    assert!(!said.only_by_peers);
}
