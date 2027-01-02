//! Stretch markers on an audio item: added from its menu, dragged by the
//! handle at its foot, and taken away again.

use super::*;

/// Near the foot of an item, where its stretch markers' handles are.
const FOOT: f32 = 0.94;

#[test]
fn a_stretch_marker_is_added_at_the_cursor_and_dragged_by_its_handle() {
    let (mut h, _, _, clip) = Harness::new();
    h.ctx.enable_accesskit();
    h.settle();
    let at = h.at(4.0, 0, BODY);
    h.right_click(at);
    h.settle();
    h.click(h.below("Add stretch marker at cursor Shift+W", at));
    let marked = h.clip(clip);
    assert_eq!(marked.stretch_markers.len(), 3, "the marker and the item's two ends");
    close(marked.source_time(4.0), 2.0, 1.0e-9);

    h.drag(h.at(4.0, 0, FOOT), h.at(5.0, 0, FOOT));
    let moved = h.clip(clip);
    close(moved.timeline_time(2.0), 5.0, 0.02);
    close(moved.end(), 6.0, 0.0);
    close(moved.source_time(6.0), 4.0, 1.0e-9);

    h.ctrl(Key::Z);
    close(h.clip(clip).timeline_time(2.0), 4.0, 1.0e-9);
    h.ctrl(Key::Z);
    assert!(h.clip(clip).stretch_markers.is_empty(), "each step undoes in one");
}

#[test]
fn a_stretch_marker_is_removed_from_its_own_menu() {
    let (mut h, _, _, clip) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.session.project.add_stretch_marker(clip, 4.0);
    h.app.session.project.move_stretch_marker(clip, 1, 4.5);
    h.app.session.checkpoint();
    h.settle();
    let handle = h.at(4.5, 0, FOOT);
    h.right_click(handle);
    h.settle();
    h.click(h.below("Remove stretch marker ", handle));
    let item = h.clip(clip);
    assert!(item.stretch_markers.is_empty(), "only the unmoved ends were left");
    close(item.source_time(5.0), 3.0, 1.0e-9);
    h.ctrl(Key::Z);
    assert_eq!(h.clip(clip).stretch_markers.len(), 3);
}
