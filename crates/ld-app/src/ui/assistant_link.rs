//! Assistants working in the open window: Options > AI assistants switches it
//! on, each assistant asks first, and everything it changes is one undo step
//! that shows at the bottom of the window with an **Undo** button.
//!
//! It is off until the user switches it on, and is only ever reached through
//! the pipe in `ai::pipe`, which is for this Windows user alone. What an
//! assistant may do is the list in `ai::live`: it cannot record, arm a track,
//! open an input or use a plugin.

use super::controls::{self, Btn};
use super::dialogs::Dialog;
use super::{App, theme};
use crate::ai::live::{self, Do, Parsed, Window};
use crate::ai::pipe::{self, Incoming};
use crate::ai::{Failure, Places};
use eframe::egui::{self, Align2, Id, RichText, Vec2};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

/// How long a request waits for the user to finish what they are doing.
const WAIT_FOR_USER: Duration = Duration::from_secs(10);
/// How long what an assistant did stays shown at the bottom.
const SHOWN_FOR: Duration = Duration::from_secs(30);
/// A request older than this has been answered `busy` already, by the pipe.
const EXPIRES: Duration = Duration::from_secs(20);

struct Waiting {
    incoming: Incoming,
    parsed: Parsed,
    since: Instant,
}

#[derive(Default)]
pub(super) struct Link {
    server: Option<pipe::Server>,
    name: Option<String>,
    /// Why it could not start.
    pub error: Option<String>,
    /// Assistants the user said yes to in this run, and whether each may play.
    approved: HashMap<(String, u32), bool>,
    declined: HashSet<(String, u32)>,
    waiting: VecDeque<Waiting>,
    /// What the last change was, and when.
    last: Option<(String, Instant)>,
    /// The last one that asked, for the Options window.
    pub last_client: Option<String>,
    tried_on: bool,
}

impl Link {
    pub fn running(&self) -> bool {
        self.server.is_some()
    }

    #[cfg(test)]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// A request as if it came through the pipe from the program with number
    /// `pid`, that has already waited `age`. For tests, which share one program.
    #[cfg(test)]
    pub fn accept(&mut self, text: &str, pid: u32, age: Duration) -> std::sync::mpsc::Receiver<String> {
        let (reply, answer) = std::sync::mpsc::channel();
        let parsed = live::parse(text).expect("a request");
        let since = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
        self.waiting.push_back(Waiting { incoming: Incoming { text: text.to_string(), reply, pid }, parsed, since });
        answer
    }

    fn follow(&mut self, on: bool) {
        match (on, self.server.is_some()) {
            (true, false) if !self.tried_on => {
                self.tried_on = true;
                match pipe::user_pipe().map(|n| if cfg!(test) { unique_for_tests(&n) } else { n }) {
                    Some(name) => match pipe::Server::start(&name) {
                        Ok(server) => {
                            self.server = Some(server);
                            self.name = Some(name);
                            self.error = None;
                        }
                        Err(e) => self.error = Some(format!("Wren could not listen for assistants: {e}")),
                    },
                    None => self.error = Some("Assistants reach an open window only on Windows.".into()),
                }
            }
            (false, _) => {
                // Nothing that was said before counts once it was switched off.
                *self = Link::default();
            }
            _ => {}
        }
    }

    fn collect(&mut self) {
        while let Some(incoming) = self.server.as_ref().and_then(pipe::Server::next) {
            match live::parse(&incoming.text) {
                Ok(parsed) => {
                    self.last_client = Some(parsed.client.clone());
                    self.waiting.push_back(Waiting { incoming, parsed, since: Instant::now() });
                }
                Err(e) => {
                    let _ = incoming.reply.send(e.to_json().to_string());
                }
            }
        }
    }
}

/// Tests run side by side, so each takes a pipe of its own.
fn unique_for_tests(name: &str) -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    format!("{name}-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst))
}

fn reply(incoming: &Incoming, answer: Result<serde_json::Value, Failure>) {
    let text = match answer {
        Ok(value) => value.to_string(),
        Err(e) => e.to_json().to_string(),
    };
    let _ = incoming.reply.send(text);
}

impl App {
    /// Called every frame.
    pub(super) fn serve_assistants(&mut self, ctx: &egui::Context) {
        self.link.follow(self.settings.ai_link);
        self.link.collect();
        self.answer_assistants(ctx);
        self.show_what_assistants_did(ctx);
    }

    fn answer_assistants(&mut self, ctx: &egui::Context) {
        let user_busy = ctx.input(|i| i.pointer.any_down()) || ctx.egui_wants_keyboard_input();
        while let Some(front) = self.link.waiting.front() {
            // Whoever it says it is, it is the program Windows says: another
            // program using an approved name has to be asked about itself.
            let client = (front.parsed.client.clone(), front.incoming.pid);
            let waited = front.since.elapsed();
            // The pipe has told it `busy` by now: doing it later would be doing it twice.
            if waited >= EXPIRES {
                let next = self.link.waiting.pop_front().expect("there is a front");
                reply(&next.incoming, Err(Failure::new("busy", "The user is in the middle of something. Try again in a moment.")));
                continue;
            }
            if self.link.declined.contains(&client) {
                let next = self.link.waiting.pop_front().expect("there is a front");
                reply(&next.incoming, Err(Failure::new("declined", "The user was asked and said no.")));
                continue;
            }
            if !self.link.approved.contains_key(&client) {
                if self.dialog.is_none() {
                    self.dialog = Some(Dialog::AssistantAsks(AskForm { client: client.0, pid: client.1, may_play: false }));
                } else if waited > Duration::from_secs(20) {
                    let next = self.link.waiting.pop_front().expect("there is a front");
                    reply(&next.incoming, Err(Failure::new("busy", "The user is in the middle of something. Try again in a moment.")));
                    continue;
                }
                return;
            }
            // Never out of the user's hand: while they drag or type, it waits.
            if user_busy || self.dialog.is_some() {
                if waited >= WAIT_FOR_USER {
                    let next = self.link.waiting.pop_front().expect("there is a front");
                    reply(&next.incoming, Err(Failure::new("busy", "The user is in the middle of something. Try again in a moment.")));
                    continue;
                }
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            let next = self.link.waiting.pop_front().expect("there is a front");
            let may_play = self.link.approved.get(&client).copied().unwrap_or(false);
            self.do_for_assistant(&next, may_play);
        }
    }

    fn do_for_assistant(&mut self, next: &Waiting, may_play: bool) {
        // The project holds what the plugins hold now.
        self.capture_plugins();
        let places = Places { link_imports: self.settings.link_imports, ..Places::default() };
        let window = Window {
            project: &self.session.project,
            file: self.session.path.as_deref(),
            places: &places,
            recording: self.recording_from.is_some(),
            playing: self.playing,
            position: self.position(),
            unsaved: self.session.is_dirty(),
            may_play,
        };
        let done = live::handle(&window, &next.parsed);
        match done {
            Do::Reply(answer) => reply(&next.incoming, answer),
            Do::Replace { project, label, answer } => {
                self.session.take_from_assistant(&label, project);
                self.link.last = Some((label, Instant::now()));
                reply(&next.incoming, Ok(answer));
            }
            Do::Play { from, answer } => {
                if let Some(from) = from {
                    self.session.cursor = from;
                }
                self.play();
                // Without a device, or while the driver is stalled, nothing plays.
                if self.playing {
                    reply(&next.incoming, Ok(answer));
                } else {
                    reply(&next.incoming, Err(Failure::new("no_device", "Nothing is playing: there is no audio device, or it is not running. The user can see why in Wren.")));
                }
            }
            Do::Stop(answer) => {
                self.stop();
                reply(&next.incoming, Ok(answer));
            }
            Do::GoTo { at, answer } => {
                self.seek(at);
                reply(&next.incoming, Ok(answer));
            }
        }
    }

    /// What an assistant just did, with a way to take it back.
    fn show_what_assistants_did(&mut self, ctx: &egui::Context) {
        let Some((label, at)) = self.link.last.clone() else { return };
        if at.elapsed() > SHOWN_FOR {
            self.link.last = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        let (mut undo, mut hide) = (false, false);
        controls::window("assistant-did").anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -96.0)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Assistant").color(theme::c().dim));
                ui.label(&label);
                undo = ui.add(Btn::soft("Undo")).clicked();
                hide = ui.add(Btn::quiet("Hide")).clicked();
            });
        });
        if undo {
            self.undo();
        }
        if undo || hide {
            self.link.last = None;
        }
    }
}

/// The question when an assistant first asks to work in the window.
pub(super) struct AskForm {
    pub(super) client: String,
    /// The program that asks, by Windows' number for it.
    pub(super) pid: u32,
    pub(super) may_play: bool,
}

pub(super) fn ask(app: &mut App, ctx: &egui::Context, mut form: AskForm) -> Option<Dialog> {
    let (mut allow, mut refuse) = (false, false);
    let modal = controls::modal(Id::unique("assistant-asks")).show(ctx, |ui| {
        ui.set_width(460.0);
        ui.heading("An assistant asks to work here");
        ui.add_space(6.0);
        // What it calls itself: anything can call itself anything.
        ui.label(controls::strong(&form.client));
        ui.label(RichText::new(format!("That is the name it gave itself, which Wren cannot check. Program number {}.", form.pid)).color(theme::c().dim));
        ui.add_space(8.0);
        controls::note(ui, |ui| {
            egui::Grid::new("assistant-asks-grid").num_columns(2).spacing([20.0, 6.0]).show(ui, |ui| {
                for (name, words) in [
                    ("It can", "Change this project. Each list is one step in Edit > Undo, shown below"),
                    ("It cannot", "Record, arm a track, open an input, use plugins, or delete files"),
                    ("Until", "You close Wren, or switch this off in Options > AI assistants"),
                ] {
                    controls::name(ui, name);
                    ui.label(words);
                    ui.end_row();
                }
            });
        });
        ui.add_space(8.0);
        controls::check(ui, &mut form.may_play, "It may start playback").on_hover_text("Off means it can move the cursor and stop, but not play.");
        controls::footer(ui, |ui| {
            allow = ui.add(Btn::main("Allow")).clicked();
            refuse = ui.add(Btn::quiet("Refuse")).clicked();
        });
    });
    if allow {
        app.link.approved.insert((form.client, form.pid), form.may_play);
        return None;
    }
    if refuse || modal.should_close() {
        app.link.declined.insert((form.client, form.pid));
        return None;
    }
    Some(Dialog::AssistantAsks(form))
}
