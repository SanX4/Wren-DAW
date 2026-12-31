//! Where an effect's key is taken, chosen in its window.

use super::*;
use ld_core::KeyFrom;

#[test]
fn a_key_is_taken_where_it_is_chosen_in_the_effect_window() {
    let (mut h, first, second, _) = Harness::new();
    let gate = h.app.session.project.add_fx(Some(second), "gate", Default::default()).unwrap();
    h.app.session.project.set_fx_sidechain(gate, Some(first));
    h.app.session.checkpoint();
    h.ctx.enable_accesskit();
    h.app.fx_window = Some(Some(second));
    h.app.fx_selected = Some(gate);
    h.settle();
    let key = |h: &Harness| h.app.session.project.fx_slot(gate).unwrap().key;
    assert!(key(&h).lined_up, "a key chosen now is lined up");
    let list = h.widgets(KeyFrom::AfterEffects.name())[0];
    h.click(list);
    h.settle();
    h.click(h.below(KeyFrom::BeforeEffects.name(), list));
    assert_eq!(key(&h).from, KeyFrom::BeforeEffects);
    assert_eq!(h.app.session.undo_label(), Some("Change sidechain"));
    h.click(h.widgets("Line up with this track's sound")[0]);
    assert!(!key(&h).lined_up);
    h.ctrl(Key::Z);
    assert!(key(&h).lined_up);
}
