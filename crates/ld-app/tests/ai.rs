//! `wren-cli mcp` and `wren-cli do` as an assistant or a script runs them: the
//! program itself, over its own input and output.

use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let name = format!("wren ai tést {}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(folder.join("projects")).unwrap();
        Folder(folder)
    }

    /// `wren-cli`, with settings of its own.
    fn cli(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_wren-cli"));
        command.env("APPDATA", self.0.join("appdata")).current_dir(&self.0);
        command
    }

    fn song(&self, seconds: u32) -> PathBuf {
        let path = self.0.join("söng песня.wav");
        let spec = hound::WavSpec { channels: 1, sample_rate: 44_100, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut file = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..seconds * 44_100 {
            file.write_sample(((f64::from(i) * 0.05).sin() * 8_000.0) as i16).unwrap();
        }
        file.finalize().unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A connected assistant.
struct Client {
    server: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Client {
    fn connect(folder: &Folder) -> Self {
        let mut server = folder.cli().arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (input, output) = (server.stdin.take(), BufReader::new(server.stdout.take().unwrap()));
        let mut client = Client { server, input, output };
        let hello = client.request("initialize", json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }));
        assert_eq!(hello["protocolVersion"], "2025-11-25");
        client
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let line = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        writeln!(self.input.as_mut().unwrap(), "{line}").unwrap();
        let mut answer = String::new();
        self.output.read_line(&mut answer).unwrap();
        serde_json::from_str::<Value>(&answer).unwrap_or_else(|e| panic!("{e}: {answer:?}"))["result"].clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let result = self.request("tools/call", json!({ "name": tool, "arguments": arguments }));
        assert_eq!(result["isError"], false, "{result}");
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    /// Makes a project with a song, and gives its file.
    fn practise(&mut self, folder: &Folder, song: &Path) -> String {
        let made = self.call("wren_make", json!({ "do": "project.create", "name": "Práctice", "location": folder.0.join("projects") }));
        let changes = json!([{ "do": "song.open", "file": song }, { "do": "song.set_loop", "from": 1, "to": 2 }, { "do": "song.set_speed", "percent": 50 }]);
        self.call("wren_edit", json!({ "project": made["project"], "revision": made["revision"], "changes": changes }));
        made["project"].as_str().unwrap().to_string()
    }

    /// Closes the connection, and waits for the program to go by itself.
    fn leave(mut self) {
        self.input = None;
        let asked = Instant::now();
        while self.server.try_wait().unwrap().is_none() {
            assert!(asked.elapsed() < Duration::from_secs(20), "the program did not end with its connection");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn audio_files(folder: &Path) -> Vec<String> {
    let names = fs::read_dir(folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    names.filter(|n| [".wav", ".mp3", ".tmp"].iter().any(|x| n.ends_with(x))).collect()
}

#[test]
fn an_assistant_makes_a_loop_and_exports_it() {
    let folder = Folder::new();
    let song = folder.song(4);
    let mut client = Client::connect(&folder);
    let project = client.practise(&folder, &song);
    let started = client.call("wren_make", json!({ "do": "export.start", "project": project, "type": "wav", "range": "loop", "tail": false }));
    let done = client.call("wren_make", json!({ "do": "export.status", "job": started["job"], "wait": 30 }));
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["seconds"], 2.0, "one second at half speed");
    assert!(started.get("warnings").is_none(), "{started}");
    let all = client.call("wren_make", json!({ "do": "export.start", "project": project, "type": "wav" }));
    assert!(all["warnings"][0].as_str().unwrap().contains("only the song's chosen loop"), "{all}");
    let file = PathBuf::from(done["file"].as_str().unwrap());
    assert_eq!(file, folder.0.join("projects").join("Práctice").join("Práctice loop.wav"));
    assert!(fs::metadata(&file).unwrap().len() > 200_000);
    client.leave();
}

#[test]
fn an_export_that_is_stopped_leaves_no_file() {
    let folder = Folder::new();
    let song = folder.song(60);
    let mut client = Client::connect(&folder);
    let project = client.practise(&folder, &song);
    let root = folder.0.join("projects").join("Práctice");
    let request = json!({ "do": "export.start", "project": project, "type": "wav" });
    let started = client.call("wren_make", request.clone());
    let stopped = client.call("wren_make", json!({ "do": "export.cancel", "job": started["job"] }));
    assert_eq!(stopped["state"], "cancelled");
    assert!(audio_files(&root).is_empty(), "{:?}", audio_files(&root));

    // The assistant goes away in the middle of two more, which is as many as
    // it gets at a time.
    client.call("wren_make", request.clone());
    client.call("wren_make", request.clone());
    let third = client.request("tools/call", json!({ "name": "wren_make", "arguments": request }));
    assert!(third["content"][0]["text"].as_str().unwrap().contains("\"busy\""), "{third}");
    client.leave();
    assert!(audio_files(&root).is_empty(), "{:?}", audio_files(&root));
}

#[test]
fn a_script_does_the_same_from_a_file() {
    let folder = Folder::new();
    let song = folder.song(3);
    let run = |request: Value| {
        // As Windows PowerShell saves it.
        fs::write(folder.0.join("list.json"), format!("\u{feff}{request}")).unwrap();
        let output = folder.cli().args(["do", "list.json"]).output().unwrap();
        let answer: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{e}: {output:?}"));
        (output.status.code(), answer)
    };
    let (code, made) = run(json!({ "do": "project.create", "name": "One", "location": folder.0.join("projects") }));
    assert_eq!(code, Some(0), "{made}");
    let (code, done) = run(json!({ "project": made["project"], "changes": [{ "do": "song.open", "file": song }] }));
    assert_eq!((code, &done["changed"]), (Some(0), &json!(true)), "{done}");
    let (code, done) = run(json!({ "do": "export.start", "project": made["project"], "type": "wav" }));
    assert_eq!((code, &done["state"]), (Some(0), &json!("done")), "it waits for the end: {done}");
    let (code, refused) = run(json!({ "do": "project.read", "project": folder.0.join("no.wren") }));
    assert_eq!((code, &refused["error"]), (Some(1), &json!("not_found")));
}
