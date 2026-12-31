//! The MIDI keyboards in use: several can play at once, each in a slot of the
//! engine's. Opening one is done on a thread of its own, as Windows can take
//! seconds over it.

use super::Audio;
use ld_engine::midi_in::{MidiInputPort, open_midi_input};
use ld_engine::{MAX_MIDI_INPUTS, MidiFeed, RecordedMidi};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

type Opened = Result<(MidiInputPort, MidiFeed), String>;

#[derive(Default)]
pub(crate) struct MidiInputs {
    /// The open inputs, each with the engine slot its notes go through.
    open: Vec<(usize, MidiInputPort)>,
    /// Inputs that could not be opened, so they are not retried every frame.
    failed: Vec<String>,
    /// Inputs being opened, and what each will give.
    opening: Vec<(String, Receiver<Opened>)>,
}

impl Audio {
    /// Opens the MIDI inputs called `wanted`, closing any others, and hands
    /// their notes to the engine. Returns an error the first time opening one
    /// fails.
    pub fn sync_midi(&mut self, wanted: &[String]) -> Option<String> {
        let controller = self.controller.as_mut()?;
        let midi = &mut self.midi;
        let wants = |name: &str| wanted.iter().any(|w| w == name);
        midi.open.retain(|(slot, port)| {
            let keep = wants(&port.name);
            if !keep {
                controller.set_midi(*slot, "", None);
            }
            keep
        });
        midi.failed.retain(|name| wants(name));
        midi.opening.retain(|(name, _)| wants(name));
        for name in wanted {
            let busy = midi.open.iter().any(|(_, p)| &p.name == name)
                || midi.failed.contains(name)
                || midi.opening.iter().any(|(n, _)| n == name);
            if !busy {
                let (send, opened) = channel();
                let asked = name.clone();
                std::thread::spawn(move || {
                    let _ = send.send(open_midi_input(&asked));
                });
                midi.opening.push((name.clone(), opened));
            }
        }

        let mut error = None;
        let mut index = 0;
        while index < midi.opening.len() {
            let opened = match midi.opening[index].1.try_recv() {
                Ok(opened) => opened,
                Err(TryRecvError::Empty) => {
                    index += 1;
                    continue;
                }
                Err(TryRecvError::Disconnected) => Err("the driver stopped".to_string()),
            };
            let (name, _) = midi.opening.remove(index);
            let free = (0..MAX_MIDI_INPUTS).find(|slot| midi.open.iter().all(|(s, _)| s != slot));
            match (opened, free) {
                (Ok((port, feed)), Some(slot)) => {
                    // Opened again if the engine is too busy to take it.
                    if controller.set_midi(slot, &name, Some(feed)) {
                        midi.open.push((slot, port));
                    }
                }
                (Ok(_), None) => {
                    midi.failed.push(name.clone());
                    error.get_or_insert(format!("Only {MAX_MIDI_INPUTS} MIDI inputs can be used at once: {name} is not."));
                }
                (Err(e), _) => {
                    midi.failed.push(name.clone());
                    error.get_or_insert(format!("Could not open the MIDI input {name}: {e}"));
                }
            }
        }
        error
    }

    /// Whether a MIDI input is in use.
    pub fn has_midi_input(&self) -> bool {
        !self.midi.open.is_empty()
    }

    /// The name of the MIDI input in engine slot `slot`.
    pub fn midi_input_in(&self, slot: u8) -> Option<&str> {
        self.midi.open.iter().find(|(s, _)| *s == usize::from(slot)).map(|(_, p)| p.name.as_str())
    }

    /// Moves the notes recorded from the MIDI inputs into `into`.
    pub fn take_recorded_midi(&mut self, into: &mut Vec<RecordedMidi>) {
        for (_, port) in &mut self.midi.open {
            port.take_recorded(into);
        }
    }
}
