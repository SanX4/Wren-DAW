//! Assistants working in the open window: off until switched on, each asks
//! first, and what they change is one undo step that is shown.

use super::*;
use crate::ai::pipe;
use serde_json::{Value, json};

/// The window, with the link switched on and its pipe listening.
fn listening() -> (Harness, String) {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.settings.ai_link = true;
    h.settle();
    let name = h.app.link.name().expect("it listens once switched on").to_string();
    (h, name)
}

/// An assistant's request, sent from a thread of its own.
fn send(name: &str, client: &str, tool: &str, request: Value) -> std::thread::JoinHandle<Value> {
    let (name, line) = (name.to_string(), json!({ "tool": tool, "request": request, "client": client }).to_string());
    std::thread::spawn(move || serde_json::from_str(&pipe::call(&name, &line).expect("the pipe")).expect("JSON back"))
}

/// Runs the window until the assistant has its answer.
fn until_answered(h: &mut Harness, call: std::thread::JoinHandle<Value>) -> Value {
    for _ in 0..600 {
        if call.is_finished() {
            return call.join().unwrap();
        }
        h.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("no answer");
}

/// The request comes through the pipe, so the question takes a moment to appear.
fn until_asked(h: &mut Harness) {
    for _ in 0..400 {
        if !h.widgets("An assistant asks to work here").is_empty() {
            return;
        }
        h.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn allow(h: &mut Harness, may_play: bool) {
    until_asked(h);
    h.settle();
    assert!(!h.widgets("An assistant asks to work here").is_empty(), "the window asks first");
    if may_play {
        h.click(h.widgets("It may start playback")[0]);
        h.settle();
    }
    h.click(h.widgets("Allow")[0]);
    h.settle();
}

#[test]
fn it_is_off_until_the_user_switches_it_on_and_off_again_when_they_switch_it_off() {
    let (mut h, ..) = Harness::new();
    h.settle();
    assert!(!h.app.link.running() && h.app.link.name().is_none(), "nothing listens by default");
    h.app.settings.ai_link = true;
    h.settle();
    assert!(h.app.link.running());
    let name = h.app.link.name().unwrap().to_string();
    h.app.settings.ai_link = false;
    h.settle();
    assert!(!h.app.link.running());
    assert!(pipe::call(&name, "{}").is_err(), "the pipe is gone");
}

#[test]
fn the_switch_is_in_the_options_and_says_what_it_does() {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.dialog = Some(dialogs::Dialog::Assistants(crate::ui::assistants::Form::new()));
    h.settle();
    assert!(!h.widgets("Let assistants work in the open window").is_empty());
    assert!(h.widgets("On. Each assistant asks first. What it changes shows at the bottom, and Undo takes it back.").is_empty());
    assert!(!h.app.settings.ai_link);
    h.click(h.widgets("Let assistants work in the open window")[0]);
    h.settle();
    assert!(h.app.settings.ai_link && h.app.link.running());
    assert!(!h.widgets("On. Each assistant asks first. What it changes shows at the bottom, and Undo takes it back.").is_empty());
}

#[test]
fn an_assistant_asks_first_and_what_it_changes_is_one_step_that_is_shown_and_undone() {
    let (mut h, name) = listening();
    let read = send(&name, "Claude Desktop", "wren_read", json!({ "do": "project.read", "project": "unsaved", "parts": ["tracks"] }));
    // Nothing is answered until the user says yes.
    for _ in 0..20 {
        h.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!read.is_finished());
    allow(&mut h, false);
    let answer = until_answered(&mut h, read);
    let before = h.app.session.project.tracks.len();
    assert_eq!(answer["tracks"].as_array().unwrap().len(), before, "{answer}");

    let edit = json!({ "revision": answer["revision"], "changes": [{ "do": "track.add", "name": "Added by an assistant" }] });
    let done = until_answered(&mut h, send(&name, "Claude Desktop", "wren_edit", edit));
    assert_eq!(done["changed"], true, "{done}");
    assert_eq!(h.app.session.project.tracks.len(), before + 1);
    assert_eq!(h.app.session.undo_label(), Some("AI: track.add"), "named as the assistant's doing");
    h.settle();
    assert!(!h.widgets("AI: track.add").is_empty(), "it shows at the bottom");

    h.click(h.widgets("Undo")[0]);
    h.settle();
    assert_eq!(h.app.session.project.tracks.len(), before, "one click takes it all back");
    assert!(h.widgets("AI: track.add").is_empty());
}

#[test]
fn a_refusal_stays_a_refusal_and_playing_needs_its_own_yes() {
    let (mut h, name) = listening();
    let first = send(&name, "Pushy", "wren_read", json!({ "do": "live.state" }));
    until_asked(&mut h);
    h.settle();
    h.click(h.widgets("Refuse")[0]);
    let answer = until_answered(&mut h, first);
    assert_eq!(answer["error"], "declined");
    // It is not asked again, and is not answered.
    let again = until_answered(&mut h, send(&name, "Pushy", "wren_read", json!({ "do": "live.state" })));
    assert_eq!(again["error"], "declined");
    assert!(h.widgets("An assistant asks to work here").is_empty());

    // Another, allowed without playback, cannot start it.
    let other = send(&name, "Careful", "wren_play", json!({ "do": "live.play" }));
    allow(&mut h, false);
    assert_eq!(until_answered(&mut h, other)["error"], "not_allowed");
    assert!(!h.app.playing);
    let stop = until_answered(&mut h, send(&name, "Careful", "wren_play", json!({ "do": "live.stop" })));
    assert_eq!(stop["playing"], false, "stopping is always fine");
}

#[test]
fn while_recording_or_when_the_user_changed_it_nothing_is_edited() {
    let (mut h, name) = listening();
    let pending = send(&name, "Claude", "wren_read", json!({ "do": "live.state" }));
    allow(&mut h, false);
    let revision = until_answered(&mut h, pending)["revision"].as_str().unwrap().to_string();

    h.app.recording_from = Some(0.0);
    let edit = json!({ "revision": revision, "changes": [{ "do": "track.add" }] });
    assert_eq!(until_answered(&mut h, send(&name, "Claude", "wren_edit", edit.clone()))["error"], "busy");
    h.app.recording_from = None;

    // The user changes something after the assistant read.
    h.app.session.project.add_track("Mine");
    h.app.session.checkpoint();
    assert_eq!(until_answered(&mut h, send(&name, "Claude", "wren_edit", edit))["error"], "project_changed");
    assert!(h.app.session.project.tracks.iter().all(|t| t.name != "Track 3"), "nothing was added");
}

#[test]
fn what_cannot_be_asked_for_is_refused_and_the_project_is_untouched() {
    let (mut h, name) = listening();
    let pending = send(&name, "Claude", "wren_read", json!({ "do": "live.state" }));
    allow(&mut h, true);
    let revision = until_answered(&mut h, pending)["revision"].as_str().unwrap().to_string();
    let before = h.app.session.project.clone();
    for (tool, request) in [
        ("wren_play", json!({ "do": "record.start" })),
        ("wren_edit", json!({ "revision": revision, "changes": [{ "do": "track.set_input", "track": 1 }] })),
        ("wren_edit", json!({ "revision": revision, "changes": [{ "do": "plugin.add", "track": 1 }] })),
        ("wren_make", json!({ "do": "export.start" })),
        ("wren_edit", json!({ "revision": revision, "changes": [{ "do": "history.undo" }] })),
    ] {
        let answer = until_answered(&mut h, send(&name, "Claude", tool, request.clone()));
        assert!(["not_allowed", "bad_value"].contains(&answer["error"].as_str().unwrap_or("")), "{request}: {answer}");
    }
    assert!(h.app.session.project.same_content(&before));
    assert!(h.app.recording_from.is_none());
    assert!(h.app.session.undo_label().is_none_or(|l| !l.starts_with("AI")));
}

#[test]
fn a_stranger_on_the_pipe_who_is_not_json_gets_an_error_and_changes_nothing() {
    let (mut h, name) = listening();
    let before = h.app.session.project.clone();
    let line = std::thread::spawn({
        let name = name.clone();
        move || pipe::call(&name, "{\"tool\":\"wren_edit\",\"request\":{\"changes\":[{\"do\":\"track.add\"}]},\"sudo\":true}").unwrap()
    });
    for _ in 0..200 {
        if line.is_finished() {
            break;
        }
        h.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let answer: Value = serde_json::from_str(&line.join().unwrap()).unwrap();
    assert_eq!(answer["error"], "bad_value");
    assert!(h.app.session.project.same_content(&before));
    assert!(h.widgets("An assistant asks to work here").is_empty(), "no question for what is not a request");
}

#[test]
fn an_approval_is_for_that_program_and_a_request_that_waited_too_long_is_not_done_late() {
    let (mut h, _) = listening();
    let state = json!({ "tool": "wren_read", "request": { "do": "live.state" }, "client": "Claude Desktop" }).to_string();
    // One program is allowed under that name.
    let first = h.app.link.accept(&state, 100, std::time::Duration::ZERO);
    until_asked(&mut h);
    allow(&mut h, false);
    h.frame(vec![]);
    assert!(first.try_recv().unwrap().contains("revision"));
    // The same name from another program is a stranger, and is asked about.
    let other = h.app.link.accept(&state, 200, std::time::Duration::ZERO);
    until_asked(&mut h);
    assert!(other.try_recv().is_err(), "not answered before the user says");
    h.click(h.widgets("Refuse")[0]);
    h.settle();
    assert!(other.try_recv().unwrap().contains("declined"));
    // The first program is still allowed, without a question.
    let again = h.app.link.accept(&state, 100, std::time::Duration::ZERO);
    h.frame(vec![]);
    assert!(again.try_recv().unwrap().contains("revision"));
    assert!(h.widgets("An assistant asks to work here").is_empty());
    // One the pipe has already called busy is not done afterwards.
    let edit = json!({ "tool": "wren_edit", "request": { "revision": "x", "changes": [{ "do": "track.add" }] }, "client": "Claude Desktop" }).to_string();
    let tracks = h.app.session.project.tracks.len();
    let late = h.app.link.accept(&edit, 100, std::time::Duration::from_secs(21));
    h.frame(vec![]);
    assert!(late.try_recv().unwrap().contains("busy"));
    assert_eq!(h.app.session.project.tracks.len(), tracks);
}

#[test]
fn playing_without_a_device_says_so_instead_of_saying_it_plays() {
    let (mut h, name) = listening();
    let pending = send(&name, "Claude", "wren_read", json!({ "do": "live.state" }));
    allow(&mut h, true);
    until_answered(&mut h, pending);
    h.app.audio.controller = None;
    let answer = until_answered(&mut h, send(&name, "Claude", "wren_play", json!({ "do": "live.play" })));
    assert_eq!(answer["error"], "no_device", "{answer}");
}
