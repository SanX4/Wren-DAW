//! The Practice screen beyond one song played round: many songs, another file
//! for the song, the Speed Trainer while recording, and hearing only the song
//! and the guitar.

use super::*;

/// A menu line, with or without a shortcut beside it.
fn line(h: &Harness, text: &str) -> Vec<Pos2> {
    [h.widgets(text), h.widgets(&format!("{text} "))].concat()
}

#[test]
fn the_trainer_counts_each_time_round_at_the_speed_the_engine_played() {
    let mut h = practising();
    h.app.change_song("Change loop", |p| p.set_song_range(0.0, 0.4));
    let trainer = ld_core::SongTrainer { enabled: true, from: 0.5, to: 0.7, step: 0.1, every: 2 };
    h.app.change_song("Change Speed Trainer", |p| p.set_song_trainer(trainer));
    h.settle();
    let made = |h: &Harness, speed: f64| {
        let project = &h.app.session.project;
        let clip = project.song_clip_at(speed).unwrap();
        h.app.audio.library.has_stretched(&ld_engine::StretchKey::of(&project.song_media().unwrap().path, &clip))
    };
    wait_until(&mut h, "the first speed's slowed copy", |h| made(h, 0.5));
    h.app.toggle_song();
    h.app.practice.song.trainer.as_mut().unwrap().recording = true;
    let began = Instant::now();
    while h.app.trainer_speeds_so_far().len() < 9 {
        assert!(began.elapsed() < Duration::from_secs(30), "the loop did not go round");
        std::thread::sleep(Duration::from_millis(1));
        h.frame(Vec::new());
    }
    // Two times round at each speed at least, more while the next copy is
    // made, and the target held.
    let speeds = h.app.trainer_speeds_so_far();
    let mut runs: Vec<(f64, usize)> = Vec::new();
    for &speed in &speeds {
        match runs.last_mut() {
            Some((s, n)) if *s == speed => *n += 1,
            _ => runs.push((speed, 1)),
        }
    }
    let order: Vec<f64> = runs.iter().map(|r| r.0).collect();
    assert_eq!(order[..2], [0.5, 0.6], "{speeds:?}");
    assert!(runs[..runs.len() - 1].iter().all(|r| r.1 >= 2), "{speeds:?}");
    // The time round now is as long as the loop the engine plays.
    let laps = h.app.session.project.song_laps(&speeds);
    let position = h.app.audio.controller.as_ref().unwrap().position();
    assert!(position <= laps[laps.len() - 1] + 1e-6, "{position} into a lap of {}", laps[laps.len() - 1]);
}

#[test]
fn takes_recorded_while_the_trainer_ran_are_cut_at_each_speed_and_the_song_follows() {
    let mut h = practising();
    h.app.change_song("Change loop", |p| p.set_song_range(0.0, 1.0));
    h.settle();
    let guitar = h.app.session.project.tracks[1].id;
    let speeds = [0.5, 0.5, 0.6, 0.7];
    let laps = h.app.session.project.song_laps(&speeds);
    close(laps[0], 2.0, 1e-9);
    close(laps[2], 1.0 / 0.6, 1e-9);
    let duration = laps.iter().sum::<f64>() + 0.5;
    let file = PathBuf::from(r"C:\wren-test\practice-take.wav");
    h.app.session.place_take(file, duration, 1, RATE, guitar, 0.0, Some((0.0, laps[0])), &speeds).unwrap();
    let track = h.app.session.project.track(guitar).unwrap().clone();
    let lengths: Vec<f64> = track.takes.iter().flat_map(|l| &l.clips).map(|c| c.length).collect();
    assert_eq!(lengths.len(), 4, "{lengths:?}");
    for (length, lap) in lengths.iter().zip(&laps) {
        close(*length, *lap, 1e-9);
    }
    // The take that plays was made at 70%: the song now plays at that speed.
    close(track.clips[0].length, laps[3], 1e-9);
    close(h.app.session.project.song.as_ref().unwrap().speed, 0.7, 1e-9);
    close(h.app.session.project.song_clip().unwrap().length, laps[3], 1e-9);
    // One step back takes both away.
    h.ctrl(Key::Z);
    assert!(h.app.session.project.track(guitar).unwrap().takes.is_empty());
    assert_eq!(h.app.session.project.song.as_ref().unwrap().speed, 1.0);
}

#[test]
fn only_the_song_and_the_guitar_are_heard_while_practising() {
    let mut h = practising();
    h.ctx.enable_accesskit();
    h.window = Vec2::new(1360.0, 1400.0);
    h.settle();
    assert!(h.app.practice.song.sent.is_none(), "the project goes to the engine as it is");
    let label = h.app.session.undo_label().map(str::to_string);
    h.click(h.widgets("Hear only the song and your guitar")[0]);
    h.settle();
    assert!(h.app.settings.song_and_guitar_only);
    let project = &h.app.session.project;
    let song = project.song.as_ref().unwrap().track;
    let guitar = h.app.practice.track.expect("a guitar track");
    let (_, _, sent) = h.app.practice.song.sent.as_ref().expect("a copy goes in its place");
    let mut heard: Vec<TrackId> = sent.audible_tracks().into_iter().collect();
    heard.sort();
    let mut wanted = vec![song, guitar];
    wanted.sort();
    assert_eq!(heard, wanted);
    assert!(project.tracks.iter().all(|t| !t.solo), "the project's own tracks are left as they are");
    assert_eq!(h.app.session.undo_label().map(str::to_string), label, "nor is it a change to undo");
    // The Arrange screen hears everything.
    let ctx = h.ctx.clone();
    h.app.switch_screen(super::super::practice::Screen::Arrange, &ctx, false);
    h.settle();
    assert!(h.app.practice.song.sent.is_none());
}

#[test]
fn a_new_file_for_the_song_asks_whether_to_keep_its_loops() {
    let folder = crate::recovery::tests::TempDir::new();
    let other = folder.0.join("live.wav");
    ld_media::write_wav(&other, &AudioData::new(vec![vec![0.25; RATE as usize * 6]], RATE), ld_media::WavFormat::Pcm16).unwrap();
    let mut h = practising();
    h.ctx.enable_accesskit();
    h.app.change_song("Change loop", |p| p.set_song_range(2.0, 4.0));
    h.settle();

    h.app.replace_song(other.clone());
    h.settle();
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::KeepLoops(_))));
    h.click(h.widgets("Cancel")[0]);
    assert!(h.app.dialog.is_none());
    h.settle();
    assert_ne!(h.app.session.project.song_media().unwrap().path, other, "nothing changed");

    h.app.replace_song(other.clone());
    h.settle();
    h.click(h.widgets("Keep the loops")[0]);
    wait_until(&mut h, "reading the new file", |h| h.app.session.project.song_media().is_some_and(|m| m.path == other));
    let song = h.app.session.project.song.clone().unwrap();
    assert_eq!(song.loops.len(), 1);
    close(song.loops[0].start, 2.0, 1e-9);
    close(song.loops[0].end, 4.0, 1e-9);
    assert_eq!(h.app.session.undo_label(), Some("Open song"));
    h.ctrl(Key::Z);
    assert_ne!(h.app.session.project.song_media().unwrap().path, other);

    // The same file again keeps its loops without asking.
    let same = h.app.session.project.song_media().unwrap().path.clone();
    h.app.replace_song(same);
    h.settle();
    assert!(h.app.dialog.is_none());
}

#[test]
fn a_long_songs_menu_scrolls_and_finds_a_song_by_name() {
    let folder = crate::recovery::tests::TempDir::new();
    let mut h = practising();
    h.ctx.enable_accesskit();
    for n in 0..45 {
        let file = folder.0.join(format!("{n}.wren"));
        std::fs::write(&file, "{}").unwrap();
        let name = if n == 0 { "Shadow Moses".to_string() } else { format!("Song {n}") };
        h.app.settings.remember_song(&file, &name);
    }
    assert_eq!(h.app.settings.practice_songs.len(), 45);
    h.settle();
    h.click(h.widgets("Songs")[0]);
    h.settle();
    let newest = line(&h, "Song 44");
    assert!(!newest.is_empty(), "the newest first");
    let oldest = line(&h, "Shadow Moses");
    assert!(oldest.iter().all(|p| p.y > newest[0].y + 380.0), "the oldest is further down, out of sight: {oldest:?}");
    h.click(h.widgets("Find a song")[0]);
    h.frame(vec![Event::Text("shadow".to_string())]);
    h.settle();
    assert!(!line(&h, "Shadow Moses").is_empty(), "typed {:?}, menu open: {}", h.app.practice.song.find, !line(&h, "New song...").is_empty());
    assert!(line(&h, "Song 44").is_empty());
}
