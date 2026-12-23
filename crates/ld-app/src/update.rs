//! Asking GitHub whether there is a newer Wren, and downloading it when told to.
//! Nothing else in Wren goes online. The check runs from the Help menu, and at
//! start unless that is switched off. What is downloaded is put in place by
//! [`crate::install`].

use crate::install::{self, Kind, Ready};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, TryRecvError};

/// Where the program and its source code are published.
pub const HOME_PAGE: &str = "https://github.com/SanX4/Wren-DAW";
/// The page a newer version is downloaded from. It is fixed here: no address
/// from the reply is ever opened.
pub const DOWNLOAD_PAGE: &str = "https://github.com/SanX4/Wren-DAW/releases/latest";
const API_HOST: &str = "api.github.com";
const API_PATH: &str = "/repos/SanX4/Wren-DAW/releases/latest";
const DOWNLOAD_HOST: &str = "github.com";
/// Far more than a release's description needs.
const MOST_REPLY: u64 = 1 << 20;
/// Far more than Wren needs. A larger file is not downloaded.
const MOST_DOWNLOAD: u64 = 256 << 20;
const STOPPED: &str = "Stopped.";

/// A file of a release, as GitHub describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub size: u64,
    pub sha256: [u8; 32],
}

/// A release that is newer than this program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    /// As `0.6.0`.
    pub version: String,
    /// The setup program and the portable zip. `None` if the release has no such
    /// file, or GitHub gives no checksum to hold it against.
    pub setup: Option<Asset>,
    pub portable: Option<Asset>,
}

impl Release {
    /// The file that brings a copy of this `kind` up to date.
    pub fn asset(&self, kind: &Kind) -> Option<&Asset> {
        match kind {
            Kind::Installed { .. } => self.setup.as_ref(),
            Kind::Portable => self.portable.as_ref(),
        }
    }
}

/// What a release calls the file for a copy of this `kind`. Names and addresses
/// are made here from the version's three numbers: none is taken from GitHub's
/// reply.
fn file_name(version: &str, kind: &Kind) -> String {
    match kind {
        Kind::Installed { .. } => format!("Wren-{version}-windows-x64-setup.exe"),
        Kind::Portable => format!("Wren-{version}-windows-x64-portable.zip"),
    }
}

/// The version of this program.
pub fn running() -> String {
    // So that a developer build can try updating to a release that is out.
    #[cfg(feature = "ui-test")]
    if let Ok(version) = std::env::var("WREN_PRETEND_VERSION") {
        return version;
    }
    env!("CARGO_PKG_VERSION").to_string()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// The latest release is newer than this program.
    Newer(Release),
    /// There is nothing newer.
    Newest,
    /// GitHub could not be asked, and why.
    Failed(String),
}

/// The three numbers of a version such as `v0.5.0`.
pub(crate) fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.');
    let mut next = || parts.next()?.parse().ok();
    let read = [next()?, next()?, next()?];
    parts.next().is_none().then_some(read)
}

/// What GitHub's description of the latest release means for the version
/// `running` here.
fn judge(reply: &[u8], running: &str) -> Answer {
    let reply = serde_json::from_slice::<serde_json::Value>(reply).unwrap_or_default();
    let latest = reply.get("tag_name").and_then(|tag| numbers(tag.as_str()?));
    match (latest, numbers(running)) {
        (Some(latest), Some(running)) if latest > running => {
            let version = format!("{}.{}.{}", latest[0], latest[1], latest[2]);
            let find = |kind| asset(&reply, &file_name(&version, &kind));
            Answer::Newer(Release {
                setup: find(Kind::Installed { everyone: false }),
                portable: find(Kind::Portable),
                version,
            })
        }
        (Some(_), Some(_)) => Answer::Newest,
        _ => Answer::Failed("GitHub's answer did not name a version.".into()),
    }
}

/// What the reply says about the file called `name`.
fn asset(reply: &serde_json::Value, name: &str) -> Option<Asset> {
    let named = |file: &&serde_json::Value| file.get("name").and_then(|n| n.as_str()) == Some(name);
    let file = reply.get("assets")?.as_array()?.iter().find(named)?;
    let size = file.get("size")?.as_u64()?;
    let sha256 = checksum(file.get("digest")?.as_str()?)?;
    (1..=MOST_DOWNLOAD).contains(&size).then_some(Asset { size, sha256 })
}

/// Reads `sha256:` and 64 hexadecimal digits.
fn checksum(text: &str) -> Option<[u8; 32]> {
    let digits = text.strip_prefix("sha256:")?;
    if digits.len() != 64 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut sum = [0; 32];
    for (byte, at) in sum.iter_mut().zip((0..64).step_by(2)) {
        *byte = u8::from_str_radix(&digits[at..at + 2], 16).ok()?;
    }
    Some(sum)
}

/// Whether `file` is the one GitHub described, whole and unchanged.
fn matches(file: &[u8], asset: &Asset) -> Result<(), String> {
    if file.len() as u64 != asset.size || install::sha256(file)? != asset.sha256 {
        return Err("The download is damaged or not the file GitHub lists, so it was thrown away.".into());
    }
    Ok(())
}

/// A new version being downloaded and made ready, on a thread of its own.
/// Dropping it stops the download.
pub struct Download {
    pub version: String,
    /// How many bytes there are, and how many are here.
    pub size: u64,
    here: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    done: mpsc::Receiver<Result<Ready, String>>,
    /// Kept once it is known.
    end: Option<Result<Ready, String>>,
}

impl Drop for Download {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Download {
    /// Starts fetching the file that brings a copy of this `kind` up to date;
    /// `None` if the release has no such file. `wake` is called when it is ready
    /// or fails.
    pub fn start(release: &Release, kind: Kind, wake: impl Fn() + Send + 'static) -> Option<Self> {
        let asset = release.asset(&kind)?.clone();
        let (send, done) = mpsc::channel();
        let (here, cancel) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (version, size) = (release.version.clone(), asset.size);
        let (counted, stop, wanted) = (here.clone(), cancel.clone(), version.clone());
        std::thread::spawn(move || {
            let name = file_name(&wanted, &kind);
            let path = format!("/SanX4/Wren-DAW/releases/download/v{wanted}/{name}");
            let result = fetch(DOWNLOAD_HOST, &path, asset.size, &counted, &stop).and_then(|file| {
                matches(&file, &asset)?;
                install::prepare(&file, &name, &wanted, kind, &stop)
            });
            let _ = send.send(result);
            wake();
        });
        Some(Self { version, size, here, cancel, done, end: None })
    }

    /// One that is `here` bytes along, or has ended, so tests stay off the
    /// network, and so do pictures of the window.
    #[cfg(any(test, feature = "ui-test"))]
    pub(crate) fn at(version: &str, here: u64, size: u64, end: Option<Result<Ready, String>>) -> Self {
        let (send, done) = mpsc::channel();
        // Left open, as the thread of a real one would.
        std::mem::forget(send);
        let here = Arc::new(AtomicU64::new(here));
        Self { version: version.into(), size, here, cancel: Default::default(), done, end }
    }

    /// How many bytes have come.
    pub fn here(&self) -> u64 {
        self.here.load(Ordering::Relaxed).min(self.size)
    }

    /// How it ended, once it has.
    pub fn end(&mut self) -> Option<&Result<Ready, String>> {
        if self.end.is_none() {
            self.end = match self.done.try_recv() {
                Ok(end) => Some(end),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("The download stopped before it finished.".into())),
            };
        }
        self.end.as_ref()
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
    match fetch(API_HOST, API_PATH, MOST_REPLY, &AtomicU64::new(0), &AtomicBool::new(false)) {
        Ok(reply) => judge(&reply, &running()),
        Err(reason) => Answer::Failed(reason),
    }
}

/// What is at `path` on `host`, through Windows' own HTTPS, which follows the
/// system's proxy settings and certificates. It follows GitHub to the server it
/// keeps files on, and never from HTTPS to plain HTTP. `here` counts the bytes
/// that have come; more than `most` is an error.
#[cfg(windows)]
fn fetch(host: &str, path: &str, most: u64, here: &AtomicU64, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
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
        let server = handle(WinHttpConnect(session.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = handle(WinHttpOpenRequest(
            server.0,
            w!("GET"),
            &HSTRING::from(path),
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
        let mut piece = [0u8; 16384];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(STOPPED.into());
            }
            let mut read = 0;
            WinHttpReadData(request.0, piece.as_mut_ptr().cast(), piece.len() as u32, &mut read).map_err(failed)?;
            if read == 0 {
                return Ok(reply);
            }
            reply.extend_from_slice(&piece[..read as usize]);
            here.store(reply.len() as u64, Ordering::Relaxed);
            if reply.len() as u64 > most {
                return Err("GitHub sent more than it said it would.".into());
            }
        }
    }
}

#[cfg(not(windows))]
fn fetch(_: &str, _: &str, _: u64, _: &AtomicU64, _: &AtomicBool) -> Result<Vec<u8>, String> {
    Err("Checking for updates works only on Windows.".into())
}

/// Opens one of Wren's own pages, such as [`HOME_PAGE`] or [`DOWNLOAD_PAGE`], in
/// the web browser.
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

    fn newer(version: &str) -> Answer {
        Answer::Newer(Release { version: version.into(), ..Release::default() })
    }

    #[test]
    fn only_a_higher_version_counts_as_newer() {
        assert_eq!(judge(&release("v0.6.0"), "0.5.0"), newer("0.6.0"));
        assert_eq!(judge(&release("v0.5.1"), "0.5.0"), newer("0.5.1"));
        assert_eq!(judge(&release("v1.0.0"), "0.5.0"), newer("1.0.0"));
        // By numbers, not by letters.
        assert_eq!(judge(&release("v0.10.0"), "0.9.0"), newer("0.10.0"));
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

    /// A release as GitHub describes it, with these files.
    fn with_files(files: &str) -> Release {
        let reply = format!(r#"{{"tag_name":"v0.8.0","assets":[{files}]}}"#);
        match judge(reply.as_bytes(), "0.7.0") {
            Answer::Newer(release) => release,
            other => panic!("{other:?}"),
        }
    }

    const SUM: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn each_kind_of_copy_gets_its_own_file() {
        let release = with_files(&format!(
            r#"{{"name":"SHA256SUMS.txt","size":201,"digest":"sha256:{SUM}"}},
               {{"name":"Wren-0.8.0-windows-x64-setup.exe","size":3,"digest":"sha256:{SUM}"}},
               {{"name":"Wren-0.8.0-windows-x64-portable.zip","size":4,"digest":"sha256:{SUM}"}}"#
        ));
        assert_eq!(release.asset(&Kind::Installed { everyone: true }).unwrap().size, 3);
        assert_eq!(release.asset(&Kind::Portable).unwrap().size, 4);
    }

    #[test]
    fn a_file_without_a_good_checksum_is_not_offered() {
        let name = "Wren-0.8.0-windows-x64-setup.exe";
        for rest in [
            r#""size":3"#.to_string(),
            r#""size":3,"digest":null"#.into(),
            r#""size":3,"digest":"sha256:12""#.into(),
            format!(r#""size":3,"digest":"md5:{SUM}""#),
            format!(r#""size":3,"digest":"sha256:{}""#, SUM.replace('b', "g")),
            format!(r#""size":0,"digest":"sha256:{SUM}""#),
            format!(r#""size":99999999999,"digest":"sha256:{SUM}""#),
        ] {
            assert_eq!(with_files(&format!(r#"{{"name":"{name}",{rest}}}"#)).setup, None, "{rest}");
        }
        // Another version's file is not this one's.
        assert_eq!(with_files(&format!(r#"{{"name":"Wren-0.7.0-windows-x64-setup.exe","size":3,"digest":"sha256:{SUM}"}}"#)).setup, None);
    }

    #[cfg(windows)]
    #[test]
    fn a_changed_or_cut_download_is_refused() {
        let asset = Asset { size: 3, sha256: checksum(&format!("sha256:{SUM}")).unwrap() };
        assert_eq!(matches(b"abc", &asset), Ok(()));
        assert!(matches(b"abd", &asset).is_err());
        assert!(matches(b"ab", &asset).is_err());
        assert!(matches(b"", &asset).is_err());
    }

    #[test]
    fn a_download_that_stops_without_a_word_is_a_failure() {
        let (send, done) = mpsc::channel();
        drop(send);
        let mut download = Download::at("0.8.0", 1, 3, None);
        download.done = done;
        assert!(download.end().unwrap().is_err());
    }

    #[test]
    fn this_programs_own_version_can_be_compared() {
        assert!(numbers(env!("CARGO_PKG_VERSION")).is_some());
    }

    /// Asks the real GitHub. Run it by name with `--ignored`.
    #[test]
    #[ignore = "needs the network"]
    fn github_names_the_latest_release() {
        let reply = fetch(API_HOST, API_PATH, MOST_REPLY, &AtomicU64::new(0), &AtomicBool::new(false)).unwrap();
        let Answer::Newer(release) = judge(&reply, "0.0.1") else { panic!("{}", String::from_utf8_lossy(&reply)) };
        println!("{release:?}");
        assert!(release.setup.is_some() && release.portable.is_some());
    }
}
