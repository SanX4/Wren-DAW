//! MIDI keyboards: notes played on one go to the armed instrument tracks, and
//! are recorded while recording.

use crate::processor::{MidiFeed, RecordedMidi};
use midir::{Ignore, MidiInput, MidiInputConnection};
use rtrb::{Consumer, RingBuffer};

/// Notes waiting for the audio thread. More than a hand can play in a block.
const WAITING: usize = 1024;
/// Notes recorded and not yet collected by the editor.
const RECORDED: usize = 1 << 16;

/// The names of the MIDI inputs on this computer.
pub fn midi_inputs() -> Vec<String> {
    let Ok(input) = MidiInput::new("Wren") else { return Vec::new() };
    input.ports().iter().filter_map(|p| input.port_name(p).ok()).collect()
}

/// An open MIDI input. Closing it is letting go of it.
pub struct MidiInputPort {
    _connection: MidiInputConnection<()>,
    pub name: String,
    /// What the engine has recorded from it.
    recorded: Consumer<RecordedMidi>,
}

impl MidiInputPort {
    /// Moves the notes recorded so far into `into`.
    pub fn take_recorded(&mut self, into: &mut Vec<RecordedMidi>) {
        while let Ok(note) = self.recorded.pop() {
            into.push(note);
        }
    }
}

/// Opens the input called `name`. Gives the port and the feed to hand to the
/// engine.
pub fn open_midi_input(name: &str) -> Result<(MidiInputPort, MidiFeed), String> {
    let mut input = MidiInput::new("Wren").map_err(|e| e.to_string())?;
    input.ignore(Ignore::All);
    let port = input
        .ports()
        .into_iter()
        .find(|p| input.port_name(p).is_ok_and(|n| n == name))
        .ok_or_else(|| format!("the MIDI input {name} is not connected"))?;
    let (mut to_engine, from_input) = RingBuffer::<[u8; 3]>::new(WAITING);
    let (to_editor, recorded) = RingBuffer::<RecordedMidi>::new(RECORDED);
    let connection = input
        .connect(
            &port,
            "wren-input",
            move |_, message, _| {
                if let Some(note) = note_message(message) {
                    // A full queue drops the note rather than waiting.
                    let _ = to_engine.push(note);
                }
            },
            (),
        )
        .map_err(|e| e.to_string())?;
    let port = MidiInputPort { _connection: connection, name: name.to_string(), recorded };
    Ok((port, MidiFeed::new(from_input, to_editor)))
}

/// A note on or off from any channel, as `[status, pitch, velocity]` on
/// channel 1, with a note off always velocity 0. Anything else is `None`.
pub fn note_message(message: &[u8]) -> Option<[u8; 3]> {
    let (&status, rest) = message.split_first()?;
    let (&pitch, rest) = rest.split_first()?;
    let velocity = rest.first().copied().unwrap_or(0);
    match status & 0xF0 {
        0x90 if velocity > 0 => Some([0x90, pitch & 0x7F, velocity & 0x7F]),
        0x80 | 0x90 => Some([0x80, pitch & 0x7F, 0]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::note_message;

    #[test]
    fn only_notes_get_through() {
        assert_eq!(note_message(&[0x93, 60, 100]), Some([0x90, 60, 100]), "any channel");
        assert_eq!(note_message(&[0x90, 60, 0]), Some([0x80, 60, 0]), "velocity 0 is a release");
        assert_eq!(note_message(&[0x85, 61, 64]), Some([0x80, 61, 0]));
        assert_eq!(note_message(&[0xB0, 64, 127]), None, "the sustain pedal is not passed on yet");
        assert_eq!(note_message(&[0xF8]), None);
        assert_eq!(note_message(&[]), None);
    }
}
