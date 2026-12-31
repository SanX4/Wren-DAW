//! The way from `wren-cli` to an open Wren window: a Windows named pipe.
//!
//! Only the Windows user who runs Wren can connect (the pipe's access list names
//! that user and nobody else), connections from other computers are refused, and
//! the first instance is made with a flag that stops another program from having
//! made the name first. One request is one line of JSON each way.

use std::io;
use std::sync::mpsc::{Receiver, Sender};

/// The longest request taken, in bytes.
pub const MOST_BYTES: usize = 1 << 20;

/// A request on its way to the window, and where its answer goes.
pub struct Incoming {
    pub text: String,
    pub reply: Sender<String>,
    /// The program on the other end, as Windows says (0 if it would not say). A
    /// name an assistant gives itself can be anyone's; this cannot.
    pub pid: u32,
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::FromRawHandle;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree};
    use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows::Win32::Security::{GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::{HSTRING, PWSTR};

    /// How long the window has to answer before the assistant is told it is busy.
    const ANSWER_WITHIN: Duration = Duration::from_secs(25);
    const MOST_AT_ONCE: u32 = 8;

    /// The current Windows user's SID, as text.
    pub fn user_sid() -> Option<String> {
        // SAFETY: calls into Windows with buffers sized by Windows itself.
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
            let mut needed = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
            let mut buffer = vec![0u8; needed as usize];
            let got = GetTokenInformation(token, TokenUser, Some(buffer.as_mut_ptr().cast()), needed, &mut needed);
            let text = got.ok().and_then(|()| {
                let user = &*(buffer.as_ptr().cast::<TOKEN_USER>());
                let mut sid = PWSTR::null();
                ConvertSidToStringSidW(user.User.Sid, &mut sid).ok()?;
                let text = sid.to_string().ok();
                let _ = LocalFree(Some(HLOCAL(sid.0.cast())));
                text
            });
            let _ = CloseHandle(token);
            text
        }
    }

    /// Who may use the pipe: full access for one user, nothing for anyone else.
    pub fn owner_only(sid: &str) -> String {
        format!("D:P(A;;GA;;;{sid})")
    }

    pub fn name_for(sid: &str) -> String {
        format!(r"\\.\pipe\wren-ai-{sid}")
    }

    /// The pipe of the current user.
    pub fn user_pipe() -> Option<String> {
        user_sid().map(|sid| name_for(&sid))
    }

    pub struct Server {
        name: String,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
        requests: Receiver<Incoming>,
    }

    impl Server {
        /// Starts listening on `name`, for the current user only.
        pub fn start(name: &str) -> io::Result<Server> {
            let sid = user_sid().ok_or_else(|| io::Error::other("Windows would not say who is running Wren."))?;
            Self::start_for(name, &sid)
        }

        /// Starts listening for the user with `sid`. Used with another user's, to prove they alone get in.
        pub(super) fn start_for(name: &str, sid: &str) -> io::Result<Server> {
            let descriptor = owner_only(sid);
            let first = make_instance(name, &descriptor, true)?;
            let (send, requests) = channel();
            let stop = Arc::new(AtomicBool::new(false));
            let (name_here, stop_here) = (name.to_string(), stop.clone());
            let thread = std::thread::Builder::new().name("wren-assistants".into()).spawn(move || {
                serve(&name_here, &descriptor, first, &stop_here, &send);
            })?;
            Ok(Server { name: name.to_string(), stop, thread: Some(thread), requests })
        }

        pub fn next(&self) -> Option<Incoming> {
            self.requests.try_recv().ok()
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            // Wakes the thread, which is waiting for someone to connect.
            let _ = OpenOptions::new().read(true).write(true).open(&self.name);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    struct Descriptor(PSECURITY_DESCRIPTOR);
    impl Drop for Descriptor {
        fn drop(&mut self) {
            // SAFETY: made by ConvertStringSecurityDescriptorToSecurityDescriptorW.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }

    fn make_instance(name: &str, descriptor: &str, first: bool) -> io::Result<File> {
        let mut raw = PSECURITY_DESCRIPTOR::default();
        // SAFETY: Windows fills `raw`; it is freed by `Descriptor`.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(descriptor), SDDL_REVISION_1, &mut raw, None)
                .map_err(|e| io::Error::other(e.to_string()))?;
        }
        let held = Descriptor(raw);
        let attributes = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: held.0.0, bInheritHandle: false.into() };
        let mut open = PIPE_ACCESS_DUPLEX;
        if first {
            open |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        // SAFETY: the name and attributes live through the call.
        let handle = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(name),
                open,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                MOST_AT_ONCE,
                64 * 1024,
                64 * 1024,
                0,
                Some(&attributes),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a handle just made and owned here.
        Ok(unsafe { File::from_raw_handle(handle.0) })
    }

    fn serve(name: &str, descriptor: &str, first: File, stop: &AtomicBool, send: &Sender<Incoming>) {
        let mut next = Some(first);
        while !stop.load(Ordering::SeqCst) {
            let pipe = match next.take() {
                Some(pipe) => pipe,
                None => match make_instance(name, descriptor, false) {
                    Ok(pipe) => pipe,
                    // Too many at once: wait for one to finish.
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                },
            };
            let handle = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&pipe));
            // SAFETY: the handle belongs to `pipe`, which is alive.
            let connected = unsafe { ConnectNamedPipe(handle, None) };
            // A client that was quicker than this call is already connected.
            // (ERROR_PIPE_CONNECTED, as an HRESULT.)
            let ok = connected.as_ref().map_or_else(|e| e.code().0 as u32 == 0x8007_0217, |()| true);
            if stop.load(Ordering::SeqCst) {
                break;
            }
            if ok {
                let send = send.clone();
                let _ = std::thread::Builder::new().name("wren-assistant".into()).spawn(move || talk(pipe, &send));
            }
        }
    }

    fn talk(mut pipe: File, send: &Sender<Incoming>) {
        let mut line = Vec::new();
        let read = BufReader::new((&mut pipe).take(MOST_BYTES as u64 + 1)).read_until(b'\n', &mut line);
        let answer = match read {
            Ok(n) if n > MOST_BYTES => r#"{"error":"bad_value","message":"The request is too long."}"#.to_string(),
            Ok(0) | Err(_) => return,
            Ok(_) => {
                let (reply, answer) = channel();
                let text = String::from_utf8_lossy(&line).trim().to_string();
                let mut pid = 0u32;
                // SAFETY: the handle belongs to `pipe`, and `pid` is writable.
                unsafe {
                    let _ = GetNamedPipeClientProcessId(HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&pipe)), &mut pid);
                }
                if send.send(Incoming { text, reply, pid }).is_err() {
                    return;
                }
                match answer.recv_timeout(ANSWER_WITHIN) {
                    Ok(answer) => answer,
                    Err(RecvTimeoutError::Timeout) => r#"{"error":"busy","message":"The user is in the middle of something. Try again in a moment."}"#.to_string(),
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        };
        let _ = pipe.write_all(answer.as_bytes());
        let _ = pipe.write_all(b"\n");
        // Waits until the client has read it: disconnecting throws away what is unread.
        let _ = pipe.sync_all();
        let handle = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&pipe));
        // SAFETY: the handle belongs to `pipe`.
        unsafe {
            let _ = DisconnectNamedPipe(handle);
        }
    }

    /// Asks who we are, but cannot act as us, if the pipe turned out to be
    /// somebody else's (SECURITY_IDENTIFICATION).
    const IDENTIFY_ONLY: u32 = 1 << 16;

    /// Sends one request to the window and waits for the answer.
    pub fn call(name: &str, request: &str) -> io::Result<String> {
        let mut tries = 0;
        let mut pipe = loop {
            match OpenOptions::new().read(true).write(true).security_qos_flags(IDENTIFY_ONLY).open(name) {
                Ok(pipe) => break pipe,
                // Every instance is busy for a moment (ERROR_PIPE_BUSY).
                Err(e) if e.raw_os_error() == Some(231) && tries < 20 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(e),
            }
        };
        pipe.write_all(request.as_bytes())?;
        pipe.write_all(b"\n")?;
        let mut answer = String::new();
        BufReader::new(&mut pipe).read_line(&mut answer)?;
        Ok(answer.trim().to_string())
    }

    #[cfg(test)]
    pub(super) fn unique_name(tag: &str) -> String {
        name_for(&format!("{tag}-{}-{:?}", std::process::id(), std::time::Instant::now()).replace([' ', ':', '{', '}', '.'], ""))
    }
}

#[cfg(windows)]
pub use imp::{Server, call, name_for, owner_only, user_pipe, user_sid};

#[cfg(not(windows))]
mod other {
    use super::*;
    pub struct Server;
    impl Server {
        pub fn start(_: &str) -> io::Result<Server> {
            Err(io::Error::other("Assistants reach an open window only on Windows."))
        }
        pub fn next(&self) -> Option<Incoming> {
            None
        }
    }
    pub fn call(_: &str, _: &str) -> io::Result<String> {
        Err(io::Error::other("Assistants reach an open window only on Windows."))
    }
    pub fn user_pipe() -> Option<String> {
        None
    }
}
#[cfg(not(windows))]
pub use other::{Server, call, user_pipe};

#[cfg(all(test, windows))]
mod tests {
    use super::imp::{unique_name, Server as _S};
    use super::*;

    fn answer_one(server: &Server, text: &str) {
        // The window's side: takes the request and answers it.
        for _ in 0..200 {
            if let Some(request) = server.next() {
                assert_eq!(request.text, text);
                request.reply.send(format!("{{\"echo\":{text:?}}}")).unwrap();
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("nothing came");
    }

    #[test]
    fn a_request_goes_to_the_window_and_the_answer_comes_back() {
        let name = unique_name("trip");
        let server = Server::start(&name).expect("the pipe");
        let client = std::thread::spawn({
            let name = name.clone();
            move || call(&name, "{\"tool\":\"wren_help\"}").unwrap()
        });
        answer_one(&server, "{\"tool\":\"wren_help\"}");
        assert_eq!(client.join().unwrap(), "{\"echo\":\"{\\\"tool\\\":\\\"wren_help\\\"}\"}");
    }

    #[test]
    fn only_the_user_named_in_the_access_list_gets_in() {
        // The pipe of another user (the system account): this one is refused.
        let name = unique_name("other");
        let _server = _S::start_for(&name, "S-1-5-18").expect("the pipe");
        let refused = call(&name, "{}").expect_err("a stranger's pipe is not ours to use");
        assert_eq!(refused.raw_os_error(), Some(5), "access denied: {refused}");
    }

    #[test]
    fn the_access_list_names_one_user_and_nothing_else() {
        let sid = user_sid().expect("a user");
        assert!(sid.starts_with("S-1-5-"), "{sid}");
        assert_eq!(owner_only(&sid), format!("D:P(A;;GA;;;{sid})"), "protected, and one entry for one user");
        assert!(user_pipe().unwrap().ends_with(&sid));
    }

    #[test]
    fn a_name_cannot_be_taken_over_and_a_long_request_is_refused() {
        let name = unique_name("first");
        let _server = Server::start(&name).expect("the pipe");
        assert!(Server::start(&name).is_err(), "someone else holds this name already");
        let long = "x".repeat(MOST_BYTES + 10);
        let answer = call(&name, &long).unwrap();
        assert!(answer.contains("too long"), "{answer}");
    }

    #[test]
    fn closing_the_server_frees_the_name() {
        let name = unique_name("again");
        drop(Server::start(&name).expect("the pipe"));
        Server::start(&name).expect("the name is free again");
    }
}
