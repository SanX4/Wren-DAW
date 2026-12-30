//! MIDI keyboards: what is played on one (notes, the sustain pedal, pitch bend,
//! controllers, aftertouch and program changes) goes to the armed instrument tracks, and is recorded while
//! recording.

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
                if let Some(message) = keyboard_message(message) {
                    // A full queue drops the message rather than waiting.
                    let _ = to_engine.push(message);
                }
            },
            (),
        )
        .map_err(|e| e.to_string())?;
    let port = MidiInputPort { _connection: connection, name: name.to_string(), recorded };
    Ok((port, MidiFeed::new(from_input, to_editor)))
}

/// A note on or off, a controller, a pitch bend, aftertouch or a program
/// change from any channel, as a message on channel 1, with a note off always
/// velocity 0 and the third byte of a two-byte message 0. Anything else is
/// `None`.
pub fn keyboard_message(message: &[u8]) -> Option<[u8; 3]> {
    let (&status, rest) = message.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let second = rest.first().copied();
    match status & 0xF0 {
        0x90 if second.unwrap_or(0) > 0 => Some([0x90, first & 0x7F, second? & 0x7F]),
        0x80 | 0x90 => Some([0x80, first & 0x7F, 0]),
        // Controllers from 120 up change how a device listens, not the music.
        0xB0 if first < 120 => Some([0xB0, first, second? & 0x7F]),
        0xE0 => Some([0xE0, first & 0x7F, second? & 0x7F]),
        0xA0 => Some([0xA0, first & 0x7F, second? & 0x7F]),
        0xC0 | 0xD0 => Some([status & 0xF0, first & 0x7F, 0]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::keyboard_message;

    #[test]
    fn notes_the_pedal_pitch_bend_and_controllers_get_through() {
        assert_eq!(keyboard_message(&[0x93, 60, 100]), Some([0x90, 60, 100]), "any channel");
        assert_eq!(keyboard_message(&[0x90, 60, 0]), Some([0x80, 60, 0]), "velocity 0 is a release");
        assert_eq!(keyboard_message(&[0x85, 61, 64]), Some([0x80, 61, 0]));
        assert_eq!(keyboard_message(&[0xB2, 64, 127]), Some([0xB0, 64, 127]));
        assert_eq!(keyboard_message(&[0xE1, 0, 64]), Some([0xE0, 0, 64]));
        assert_eq!(keyboard_message(&[0xB0, 123, 0]), None, "channel mode messages are not playing");
        assert_eq!(keyboard_message(&[0xB0, 64]), None, "cut short");
        assert_eq!(keyboard_message(&[0xC3, 5]), Some([0xC0, 5, 0]), "a program change");
        assert_eq!(keyboard_message(&[0xD1, 90]), Some([0xD0, 90, 0]), "channel aftertouch");
        assert_eq!(keyboard_message(&[0xA1, 60, 30]), Some([0xA0, 60, 30]), "key aftertouch");
        assert_eq!(keyboard_message(&[0xC0]), None, "cut short");
        assert_eq!(keyboard_message(&[0xF8]), None);
        assert_eq!(keyboard_message(&[]), None);
    }
}
