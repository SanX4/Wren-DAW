//! Asking GitHub whether there is a newer Wren. Nothing else in Wren goes
//! online, and this only does so when asked to: from the Help menu, or at start
//! if the setting for it is on. Nothing is downloaded or installed.

use std::sync::mpsc::{self, TryRecvError};

/// Where the program and its source code are published.
pub const HOME_PAGE: &str = "https://github.com/SanX4/Wren-DAW";
/// The page a newer version is downloaded from. It is fixed here: no address
/// from the reply is ever opened.
pub const DOWNLOAD_PAGE: &str = "https://github.com/SanX4/Wren-DAW/releases/latest";
const API_HOST: &str = "api.github.com";
const API_PATH: &str = "/repos/SanX4/Wren-DAW/releases/latest";

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// The latest release is newer than this program: its version, as `0.6.0`.
    Newer(String),
    /// There is nothing newer.
    Newest,
    /// GitHub could not be asked, and why.
    Failed(String),
}

/// The three numbers of a version such as `v0.5.0`.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.');
    let mut next = || parts.next()?.parse().ok();
    let read = [next()?, next()?, next()?];
    parts.next().is_none().then_some(read)
}

/// What GitHub's description of the latest release means for the version
/// `running` here.
fn judge(reply: &[u8], running: &str) -> Answer {
    let latest = serde_json::from_slice::<serde_json::Value>(reply)
        .ok()
        .and_then(|release| numbers(release.get("tag_name")?.as_str()?));
    match (latest, numbers(running)) {
        (Some(latest), Some(running)) if latest > running => {
            Answer::Newer(format!("{}.{}.{}", latest[0], latest[1], latest[2]))
        }
        (Some(_), Some(_)) => Answer::Newest,
        _ => Answer::Failed("GitHub's answer did not name a version.".into()),
    }
}

/// A check under way on a thread of its own, as the network can be slow.
pub struct Check {
    answer: mpsc::Receiver<Answer>,
}

impl Check {
    /// Starts asking. `wake` is called once the answer is in.
    pub fn start(wake: impl Fn() + Send + 'static) -> Self {
        let (send, answer) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(ask());
            wake();
        });
        Self { answer }
    }

    /// A check that has its answer already, so tests stay off the network.
    #[cfg(test)]
    pub(crate) fn answered(answer: Answer) -> Self {
        let (send, receiver) = mpsc::channel();
        let _ = send.send(answer);
        Self { answer: receiver }
    }

    /// The answer, once it is in.
    pub fn poll(&self) -> Option<Answer> {
        match self.answer.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Answer::Failed("The check stopped before it finished.".into())),
        }
    }
}

fn ask() -> Answer {
    match fetch() {
        Ok(reply) => judge(&reply, env!("CARGO_PKG_VERSION")),
        Err(reason) => Answer::Failed(reason),
    }
}

/// GitHub's description of the latest release, through Windows' own HTTPS, which
/// follows the system's proxy settings and certificates.
#[cfg(windows)]
fn fetch() -> Result<Vec<u8>, String> {
    use windows::Win32::Networking::WinHttp::*;
    use windows::core::{HSTRING, PCWSTR, w};

    /// Closes a WinHTTP handle when it goes out of scope.
    struct Handle(*mut std::ffi::c_void);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle is not null and is closed only here.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    const TIMEOUT_MS: i32 = 10_000;
    /// Far more than a release's description needs.
    const MOST_BYTES: usize = 1 << 20;
    const NOT_REACHED: &str = "GitHub could not be reached. Is the computer online?";

    let handle = |raw: *mut std::ffi::c_void| (!raw.is_null()).then(|| Handle(raw)).ok_or(NOT_REACHED.to_string());
    let failed = |_| NOT_REACHED.to_string();
    // GitHub refuses requests that do not say which program is asking.
    let agent = HSTRING::from(concat!("Wren/", env!("CARGO_PKG_VERSION")));

    // SAFETY: every string is null-terminated and outlives the call it is given
    // to, every handle is checked before use and closed after the ones opened
    // from it, and each buffer is passed with its own length.
    unsafe {
        let session = handle(WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS).map_err(failed)?;
        let server = handle(WinHttpConnect(session.0, &HSTRING::from(API_HOST), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = handle(WinHttpOpenRequest(
            server.0,
            w!("GET"),
            &HSTRING::from(API_PATH),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(failed)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(failed)?;

        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(failed)?;
        if status != 200 {
            return Err(format!("GitHub answered with error {status}. Try again later."));
        }

        let mut reply = Vec::new();
        let mut piece = [0u8; 4096];
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, piece.as_mut_ptr().cast(), piece.len() as u32, &mut read).map_err(failed)?;
            if read == 0 {
                return Ok(reply);
            }
            reply.extend_from_slice(&piece[..read as usize]);
            if reply.len() > MOST_BYTES {
                return Err("GitHub's answer was too long.".into());
            }
        }
    }
}

#[cfg(not(windows))]
fn fetch() -> Result<Vec<u8>, String> {
    Err("Checking for updates works only on Windows.".into())
}

/// Opens one of Wren's own pages, [`HOME_PAGE`] or [`DOWNLOAD_PAGE`], in the web
/// browser.
#[cfg(windows)]
pub fn open_page(page: &'static str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    // SAFETY: the strings are null-terminated and outlive the call.
    let opened =
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(page), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    // Windows reports success as a number above 32.
    if opened.0 as usize > 32 { Ok(()) } else { Err(format!("Could not open the web browser. The page is {page}")) }
}

#[cfg(not(windows))]
pub fn open_page(page: &'static str) -> Result<(), String> {
    Err(format!("The page is {page}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Vec<u8> {
        format!(r#"{{"tag_name":"{tag}","name":"Wren","html_url":"https://example.com"}}"#).into_bytes()
    }

    #[test]
    fn only_a_higher_version_counts_as_newer() {
        assert_eq!(judge(&release("v0.6.0"), "0.5.0"), Answer::Newer("0.6.0".into()));
        assert_eq!(judge(&release("v0.5.1"), "0.5.0"), Answer::Newer("0.5.1".into()));
        assert_eq!(judge(&release("v1.0.0"), "0.5.0"), Answer::Newer("1.0.0".into()));
        // By numbers, not by letters.
        assert_eq!(judge(&release("v0.10.0"), "0.9.0"), Answer::Newer("0.10.0".into()));
        assert_eq!(judge(&release("v0.5.0"), "0.5.0"), Answer::Newest);
        // A build newer than the latest release, as while developing.
        assert_eq!(judge(&release("v0.4.0"), "0.5.0"), Answer::Newest);
    }

    #[test]
    fn an_answer_without_a_version_is_a_failure() {
        for reply in [&b""[..], b"<html>", b"{}", br#"{"tag_name":"nightly"}"#, br#"{"tag_name":"v1.2"}"#] {
            assert!(matches!(judge(reply, "0.5.0"), Answer::Failed(_)), "{reply:?}");
        }
    }

    #[test]
    fn this_programs_own_version_can_be_compared() {
        assert!(numbers(env!("CARGO_PKG_VERSION")).is_some());
    }

    /// Asks the real GitHub. Run it by name with `--ignored`.
    #[test]
    #[ignore = "needs the network"]
    fn github_names_the_latest_release() {
        let reply = fetch().unwrap();
        assert!(matches!(judge(&reply, "0.0.1"), Answer::Newer(_)), "{}", String::from_utf8_lossy(&reply));
        println!("{:?}", judge(&reply, "0.0.1"));
    }
}
