//! An item set to follow the tempo in the sidebar keeps its beats when
//! the tempo changes, and undo takes the change and the item back together.

use super::*;

#[test]
fn an_item_ticked_to_follow_the_tempo_keeps_its_beats() {
    let (mut h, _, _, clip) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.session.project.tempo_bpm = 120.0;
    h.app.session.checkpoint();
    super::super::inspector::open_item(&mut h.app, clip);
    h.settle();
    assert!(!h.clip(clip).follows_tempo, "off for an item that exists already");
    h.click(h.widgets("Follow tempo changes")[0]);
    assert!(h.clip(clip).follows_tempo);

    h.app.session.begin("Tempo");
    h.app.session.project.set_tempo(60.0);
    h.settle();
    let item = h.clip(clip);
    close(item.start, 4.0, 1.0e-9);
    close(item.end(), 12.0, 1.0e-9);
    close(item.speed, 0.5, 1.0e-9);

    h.ctrl(Key::Z);
    let item = h.clip(clip);
    close(item.start, 2.0, 1.0e-9);
    close(item.speed, 1.0, 0.0);
    assert!(item.follows_tempo, "the tempo and the item come back in one step");
    h.ctrl(Key::Z);
    assert!(!h.clip(clip).follows_tempo);
}
