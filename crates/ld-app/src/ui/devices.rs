//! The devices there are to choose from.
//!
//! Asking Windows for them can take seconds: its MIDI service may have to be
//! started first. So each list is made on a thread of its own, and a window
//! shows what has arrived so far instead of holding everything up.

use ld_engine::device::{asio_driver_names, input_device_names, output_device_names};
use ld_engine::midi_in::midi_inputs;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

#[derive(Default)]
pub(super) struct Listed {
    /// As found the last time they were asked for.
    pub names: Vec<String>,
    coming: Option<Receiver<Vec<String>>>,
}

impl Listed {
    /// Asks again, unless still waiting for the last answer.
    fn ask(&mut self, list: impl FnOnce() -> Vec<String> + Send + 'static) {
        if self.coming.is_some() {
            return;
        }
        let (send, coming) = channel();
        let asking = std::thread::Builder::new().name("wren-devices".into()).spawn(move || {
            let _ = send.send(list());
        });
        // Without a thread the list stays as it is.
        if asking.is_ok() {
            self.coming = Some(coming);
        }
    }

    /// Takes in the answer if it is there. True while it is still to come.
    fn waiting(&mut self) -> bool {
        match self.coming.as_ref().map(Receiver::try_recv) {
            Some(Ok(names)) => {
                self.names = names;
                self.coming = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.coming = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        self.coming.is_some()
    }
}

#[derive(Default)]
pub(super) struct Devices {
    pub outputs: Listed,
    pub inputs: Listed,
    pub midi_inputs: Listed,
    pub asio_drivers: Listed,
}

impl Devices {
    /// Starts looking again, without waiting.
    pub fn refresh(&mut self) {
        self.outputs.ask(output_device_names);
        self.inputs.ask(input_device_names);
        self.midi_inputs.ask(midi_inputs);
        self.asio_drivers.ask(asio_driver_names);
    }

    /// Looks again at the outputs and inputs of Windows audio only.
    pub fn refresh_windows(&mut self) {
        self.outputs.ask(output_device_names);
        self.inputs.ask(input_device_names);
    }

    /// Takes in what has arrived. True while more is to come.
    pub fn poll(&mut self) -> bool {
        let lists = [&mut self.outputs, &mut self.inputs, &mut self.midi_inputs, &mut self.asio_drivers];
        lists.into_iter().fold(false, |more, list| list.waiting() || more)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_answer_holds_nothing_up() {
        let (answer, held) = channel::<()>();
        let mut list = Listed::default();
        list.names = vec!["old".to_string()];
        list.ask(move || {
            let _ = held.recv();
            vec!["new".to_string()]
        });
        assert!(list.waiting(), "still looking");
        assert_eq!(list.names, ["old"], "the last answer is shown meanwhile");
        list.ask(|| unreachable!("one question at a time"));
        answer.send(()).unwrap();
        while list.waiting() {
            std::thread::yield_now();
        }
        assert_eq!(list.names, ["new"]);
    }
}
