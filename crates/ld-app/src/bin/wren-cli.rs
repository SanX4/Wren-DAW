//! Command-line tools: render without the editor, make the demo, list plugins
//! and check the audio device.

use anyhow::{Context, Result, bail};
use ld_app::ai::{self, Assistant, catalog, export, mcp};
use ld_app::install::AssistantMark;
use ld_app::settings::Settings;
use ld_core::{Project, persist};
use ld_engine::device::{
    AudioIo, OutputChoice, asio_driver_names, asio_supported, input_device_names, output_device_names,
};
use ld_engine::render::{RenderOptions, prepare};
use ld_engine::{Controller, LiveOptions, LoadedMedia, MediaLibrary};
use ld_media::{ExportFormat, ExportWriter, FileType, MP3_BIT_RATES, WavFormat};
use ld_vst::PluginHost;
use ld_vst::scan;
use std::path::{Path, PathBuf};
use std::time::Duration;

const USAGE: &str = "\
Wren command line

  wren-cli render <project.wren> <out.wav|out.flac|out.mp3> [--rate HZ] [--no-tail]
                                [--bits 16|24|32]  WAV; FLAC takes 16 or 24
                                [--kbps 128|192|256|320]  MP3
                                [--inside]  run plugins inside this program
                                instead of in a process each, which is how
                                they run otherwise (a plugin that crashes
                                then ends the render)
  wren-cli demo <new-folder>
  wren-cli plugins [--rescan]   lists the installed VST3 and CLAP plugins
  wren-cli devices
  wren-cli check-audio [--asio DRIVER | --exclusive] [--buffer SAMPLES] [--input]
                                opens an output (the Windows default unless
                                --asio is given; --exclusive opens it in
                                exclusive mode) and runs it silently for 2 s.
                                --input then also opens the input (microphone
                                or instrument) for a moment; nothing is saved
                                or played back

For AI assistants and scripts (see docs/AI-DESIGN.md):

  wren-cli mcp                  connects an AI assistant, which starts this
                                itself and speaks MCP on standard input
  wren-cli do <list.json|->     does what the file asks, and answers in JSON
  wren-cli ops [name]           lists what can be asked for, or explains one
";

fn option<'a>(args: &'a [String], name: &str) -> Result<Option<&'a str>> {
    match args.iter().position(|a| a == name) {
        Some(i) => Ok(Some(args.get(i + 1).with_context(|| format!("{name} needs a value"))?)),
        None => Ok(None),
    }
}

/// The installed plugins, loading only the files that are new or changed (all
/// of them with `everything`). The list is shared with the editor.
fn plugin_host(everything: bool) -> Result<PluginHost> {
    let mut host = PluginHost::with_cache(Settings::plugin_cache());
    let installed = scan::installed_files();
    if everything || host.catalog().is_stale(&installed) {
        let program = std::env::current_exe().context("cannot find this program's own file")?;
        let catalog = scan::update(host.catalog(), &installed, &program, everything, |done, total, file| {
            eprintln!("scanning {}/{total}: {}", done + 1, file.display());
        });
        if let Some(cache) = Settings::plugin_cache() {
            if let Err(e) = catalog.save(&cache) {
                eprintln!("warning: could not save the plugin list: {e}");
            }
        }
        host.set_catalog(catalog);
    }
    Ok(host)
}

fn plugins_command(args: &[String]) -> Result<()> {
    let host = plugin_host(args.iter().any(|a| a == "--rescan"))?;
    for plugin in host.catalog().effects() {
        println!("{}  |  {} {}  |  {}", plugin.name, plugin.vendor, plugin.version, plugin.kind);
    }
    let instruments = host.catalog().plugins().filter(|p| p.instrument).count();
    if instruments > 0 {
        println!("({instruments} instrument(s) not listed: Wren has no MIDI yet)");
    }
    for file in &host.catalog().files {
        if let Some(error) = &file.error {
            println!("could not read {}: {error}", file.path.display());
        }
    }
    Ok(())
}

fn uses_plugins(project: &Project) -> bool {
    project.fx_slots().any(|f| !f.bypass && Project::is_plugin_kind(&f.kind))
}

/// The format the output's name and the options ask for. A name that is not
/// .flac or .mp3 gets WAV.
fn export_format(output: &Path, args: &[String]) -> Result<ExportFormat> {
    let (bits, kbps) = (option(args, "--bits")?, option(args, "--kbps")?);
    let file_type = FileType::from_path(output).unwrap_or(FileType::Wav);
    if file_type != FileType::Mp3 && kbps.is_some() {
        bail!("--kbps is only for MP3");
    }
    Ok(match file_type {
        FileType::Wav => ExportFormat::Wav(match bits {
            None | Some("24") => WavFormat::Pcm24,
            Some("16") => WavFormat::Pcm16,
            Some("32") => WavFormat::Float32,
            Some(other) => bail!("unsupported bit depth {other}"),
        }),
        FileType::Flac => ExportFormat::Flac {
            bits: match bits {
                None | Some("24") => 24,
                Some("16") => 16,
                Some(other) => bail!("FLAC takes 16 or 24 bits, not {other}"),
            },
        },
        FileType::Mp3 => {
            if bits.is_some() {
                bail!("--bits is not for MP3; use --kbps");
            }
            let kbps = kbps.map_or(Ok(320), str::parse).context("--kbps takes a number")?;
            if !MP3_BIT_RATES.contains(&kbps) {
                bail!("--kbps must be 128, 192, 256 or 320");
            }
            ExportFormat::Mp3 { kbps }
        }
    })
}

fn render_command(args: &[String]) -> Result<()> {
    let [project_path, output, ..] = args else { bail!("{USAGE}") };
    let format = export_format(Path::new(output), args)?;
    let rate: u32 = match option(args, "--rate")? {
        Some(text) => text.parse().context("--rate takes a number in Hz")?,
        None => 48_000,
    };
    if !(8_000..=384_000).contains(&rate) {
        bail!("--rate must be between 8000 and 384000");
    }
    if format.sample_rate_for(rate) != rate {
        bail!("{} cannot be {rate} Hz", format.label());
    }
    let project = persist::load(Path::new(project_path))?;
    let output = std::path::absolute(output)?;
    if persist::uses_file(&project, &output) {
        bail!("refusing to overwrite audio the project uses");
    }
    if persist::same_file(Path::new(project_path), &output) {
        bail!("refusing to overwrite the project file");
    }
    let mut library = MediaLibrary::new(rate);
    for media in &project.media {
        match LoadedMedia::load(&media.path, rate, media.mix_down) {
            Ok(loaded) => library.insert(media.path.clone(), loaded),
            // Reported by the renderer if the range needs the file.
            Err(e) => eprintln!("warning: {}: {e}", media.path.display()),
        }
    }
    for key in ld_engine::render::stretching(&project, &library, 0.0, f64::MAX) {
        let Some(source) = library.get(&key.path) else { continue };
        match source.stretched(key.speed(), key.pitch(), key.part(), &|| true) {
            Ok(Some(made)) => library.insert_stretched(key, made),
            Ok(None) => {}
            Err(e) => eprintln!("warning: could not stretch {}: {e}", key.path.display()),
        }
    }
    format.check_length(rate, project.content_end()).map_err(|e| anyhow::anyhow!(e))?;
    let options = RenderOptions {
        start: 0.0,
        end: project.content_end(),
        include_tail: !args.iter().any(|a| a == "--no-tail"),
        sample_rate: rate,
    };
    // Plugins are created and destroyed here on the main thread.
    let mut host = if uses_plugins(&project) { plugin_host(false)? } else { PluginHost::new(Default::default()) };
    // As in the editor, each plugin runs in a process of its own, so that one
    // that crashes costs the render and not this program. This program is that
    // process: see `main`. `--helper` names another program to use.
    let outside = uses_plugins(&project) && !args.iter().any(|a| a == "--inside");
    if outside {
        let program = match option(args, "--helper")? {
            Some(program) => PathBuf::from(program),
            None => std::env::current_exe().context("cannot find this program's own file")?,
        };
        host.set_helper(program);
        eprintln!("plugins in their own processes");
    }
    let began = std::time::Instant::now();
    let mut offline = host.offline();
    let prepared = prepare(&project, &library, options, &mut offline);
    let problems = offline.problems().join("\n");
    let loaded = began.elapsed();
    // The file is written as the song is mixed, and put in place when it is
    // whole, before the plugins are closed, which can take a while.
    let result = match prepared {
        Ok(prepared) => ExportWriter::create(&output, format, rate, rate).map_err(anyhow::Error::from).and_then(|mut writer| {
            let streamed = prepared
                .run_to(&mut |left, right| writer.push(left, right).map_err(|e| e.to_string()), |_| true)
                .map_err(anyhow::Error::from)?;
            Ok((streamed, writer.finish()?))
        }),
        Err(e) => {
            host.shutdown();
            bail!("{e}\n{problems}");
        }
    };
    let written = began.elapsed();
    host.shutdown();
    let (streamed, done) = result?;
    println!(
        "{}: {:.2} s, {} Hz, {}, peak {:+.2} dBFS, {} thread(s), done in {:.2} s \
         (loading {:.2} s, mixing and writing {:.2} s, closing plugins {:.2} s)",
        output.display(),
        done.frames as f64 / f64::from(rate),
        rate,
        format.label(),
        ld_dsp::util::gain_to_db(done.peak),
        streamed.threads,
        written.as_secs_f64(),
        loaded.as_secs_f64(),
        (written - loaded).as_secs_f64(),
        (began.elapsed() - written).as_secs_f64()
    );
    Ok(())
}

/// Runs the real output device with an empty project, so nothing is heard.
fn check_audio(args: &[String]) -> Result<()> {
    let buffer = option(args, "--buffer")?
        .map(|text| text.parse::<u32>().context("--buffer takes a number of samples"))
        .transpose()?;
    let exclusive = args.iter().any(|a| a == "--exclusive");
    let choice = match option(args, "--asio")? {
        Some(_) if exclusive => bail!("--asio and --exclusive cannot be used together"),
        Some(driver) => OutputChoice::Asio { driver: Some(driver), buffer },
        None if exclusive => OutputChoice::Exclusive { device: None, buffer },
        None if buffer.is_some() => bail!("--buffer only works with --asio or --exclusive"),
        None => OutputChoice::Windows(None),
    };
    let (io, mut controller) = AudioIo::open(choice)?;
    println!("output: {} at {} Hz", io.output_name(), io.sample_rate());
    if let Some(note) = io.note() {
        println!("note: {note}");
    }
    let library = MediaLibrary::new(io.sample_rate());
    let project = ld_core::Project::default();
    if !controller.update(&project, &library, LiveOptions::default()) || !controller.play() {
        bail!("the engine did not accept commands");
    }
    std::thread::sleep(Duration::from_secs(2));
    let (position, playing) = (controller.position(), controller.is_playing());
    let shared = controller.shared().clone();
    controller.stop();
    std::thread::sleep(Duration::from_millis(200));
    controller.collect_garbage();
    println!(
        "callbacks: {}, buffer: {} frames, output latency: {:.1} ms, load: {:.1}%",
        shared.callbacks(),
        shared.buffer_frames(),
        shared.latency().1 * 1000.0,
        shared.cpu_load() * 100.0
    );
    println!("transport advanced {position:.3} s while playing={playing}, stopped={}", !controller.is_playing());
    if let Some(failure) = io.failure() {
        bail!("stream error: {failure}");
    }
    if shared.callbacks() == 0 || !(1.5..2.6).contains(&position) {
        bail!("the device did not run at the expected speed");
    }
    println!("audio output OK");
    if args.iter().any(|a| a == "--input") {
        check_input(io, controller)?;
    }
    Ok(())
}

/// Opens the input while output runs, then closes it, as arming and disarming a
/// track do. The input is neither recorded nor monitored.
fn check_input(mut io: AudioIo, mut controller: Controller) -> Result<()> {
    let shared = controller.shared().clone();
    let running = |what: &str| -> Result<()> {
        let before = shared.callbacks();
        std::thread::sleep(Duration::from_secs(1));
        let count = shared.callbacks() - before;
        println!("{what}: {count} output callbacks in 1 s");
        if count < 5 {
            bail!("output stopped {what}");
        }
        Ok(())
    };
    io.open_input(&mut controller, None)?;
    running("with the input open")?;
    let (name, rate, channels) = io.input_info().context("the input did not stay open")?;
    let (input, output) = shared.latency();
    println!("input: {name} at {rate} Hz, {channels} channel(s)");
    println!("reported latency: input {:.1} ms, output {:.1} ms", input * 1000.0, output * 1000.0);
    if input == 0.0 {
        bail!("no audio arrived from the input");
    }
    io.close_input(&mut controller);
    running("after closing the input")?;
    controller.collect_garbage();
    if let Some(failure) = io.failure() {
        bail!("stream error: {failure}");
    }
    println!("audio input OK");
    Ok(())
}

/// The folder this program is in, with the editor beside it.
fn programs() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}

/// Keeps what this program starts from holding on to the assistant's end of
/// the connection, which would then never close.
#[cfg(windows)]
fn keep_connection_to_ourselves() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation};
    let handles = [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()];
    for handle in handles.into_iter().filter(|h| !h.is_null()) {
        // SAFETY: the handles are this program's own and open. A failure
        // leaves them as they were.
        let _ = unsafe { SetHandleInformation(HANDLE(handle), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
    }
}

#[cfg(not(windows))]
fn keep_connection_to_ourselves() {}

fn mcp_command() -> Result<()> {
    keep_connection_to_ourselves();
    let _mark = AssistantMark::new(&programs());
    mcp::serve(std::io::stdin().lock(), std::io::stdout().lock(), Assistant::new())?;
    Ok(())
}

/// Does one request from a file. The exit code is 1 if it was refused.
fn do_command(args: &[String]) -> Result<i32> {
    let bytes = match args.first().map(String::as_str) {
        None => bail!("do needs a file, or - to read standard input"),
        Some("-") => {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut std::io::stdin().lock(), &mut bytes)?;
            bytes
        }
        Some(file) => std::fs::read(file).with_context(|| format!("cannot read {file}"))?,
    };
    let text = String::from_utf8(bytes).context("the list must be saved as UTF-8")?;
    let request = serde_json::from_str(text.trim_start_matches('\u{feff}')).context("the list is not JSON")?;
    let mut assistant = Assistant::new();
    let mut answer = Assistant::tool_of(&request).and_then(|tool| assistant.run(tool, &request, true));
    // The export would end with this program, so wait for it.
    let job = answer.as_ref().ok().and_then(|a| a.get("job")?.as_i64());
    while let (Some(job), Ok(now)) = (job, &answer) {
        if now.get("state").is_some_and(|s| s != "running") {
            break;
        }
        if let Some(percent) = now.get("percent") {
            eprint!("\r{} {percent}%   ", now["doing"].as_str().unwrap_or_default());
        }
        answer = assistant.jobs().status(job, Duration::from_millis(500));
    }
    if job.is_some() {
        eprintln!();
    }
    let (answer, worked) = match answer {
        Ok(answer) => {
            let worked = !answer.get("state").is_some_and(|s| s == "failed");
            (answer, worked)
        }
        Err(e) => (e.to_json(), false),
    };
    match answer {
        serde_json::Value::String(text) => println!("{text}"),
        answer => println!("{}", serde_json::to_string_pretty(&answer)?),
    }
    Ok(if worked { 0 } else { 1 })
}

fn ops_command(args: &[String]) -> Result<()> {
    let Some(name) = args.first() else {
        for tool in catalog::Tool::ALL {
            println!("{}: {}", tool.name(), tool.title());
            catalog::OPS.iter().filter(|o| o.tool == tool).for_each(|o| println!("  {}", o.line()));
            println!();
        }
        println!("What may be left out is in brackets. wren-cli ops <name> explains one.");
        return Ok(());
    };
    match Assistant::new().run(catalog::Tool::Help, &serde_json::json!({ "do": "help.operation", "name": name }), true) {
        Ok(found) => println!("{}", serde_json::to_string_pretty(&found["operations"])?),
        Err(e) => bail!("{}", e.message),
    }
    Ok(())
}

fn main() -> Result<()> {
    // A copy of this program is run to look inside each plugin file, and one to
    // run each plugin of a render.
    if let Some(code) = ld_vst::run_child_if_asked(std::env::args_os().skip(1)) {
        std::process::exit(code);
    }
    ld_app::on_disk::keep_marks_with_settings();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("render") => render_command(&args[1..]),
        Some("plugins") => plugins_command(&args[1..]),
        Some("demo") => {
            let folder = PathBuf::from(args.get(1).context("demo needs a folder")?);
            let project = ld_app::demo::create(&std::path::absolute(folder)?)?;
            println!("{}", project.display());
            Ok(())
        }
        Some("devices") => {
            println!("Outputs:");
            output_device_names().iter().for_each(|n| println!("  {n}"));
            println!("Inputs:");
            input_device_names().iter().for_each(|n| println!("  {n}"));
            if asio_supported() {
                println!("ASIO drivers:");
                asio_driver_names().iter().for_each(|n| println!("  {n}"));
            } else {
                println!("(this build has no ASIO support)");
            }
            Ok(())
        }
        Some("check-audio") => check_audio(&args[1..]),
        Some("mcp") => mcp_command(),
        Some("do") => std::process::exit(do_command(&args[1..])?),
        Some("ops") => ops_command(&args[1..]),
        // The next two are run by this program itself.
        Some(export::JOB) => std::process::exit(export::run_job(&programs())),
        Some("open-wren") => {
            let project = args.get(1).context("open-wren needs a project")?;
            Ok(ai::open_wren(&programs(), Path::new(project))?)
        }
        _ => {
            print!("{USAGE}");
            Ok(())
        }
    }
}
