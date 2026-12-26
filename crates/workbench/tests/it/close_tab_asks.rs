//! Closing one tab with unsaved changes asks before anything is lost, in a window of the test
//! harness (`SPEC-0059` v9.12 AK-21).

#![cfg(target_os = "macos")]

use ferris_idea_workbench::hit_targets;
use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px};

use crate::undo_redo::{done, keys, open, text, typed, until, window_of, workspace};

/// The middle of the only tab's close button, or of the tab itself.
fn tab_at(cx: &mut VisualTestContext, name: &str) -> Point<Pixels> {
    hit_targets::enable();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let r = hit_targets::get(name).unwrap_or_else(|| panic!("{name} is drawn"));
    point(px(r.x + r.w / 2.), px(r.y + r.h / 2.))
}

fn unsaved_tab_asks(in_process: bool, cx: &mut TestAppContext) {
    let tag = if in_process { "close-store" } else { "close" };
    let root = workspace(tag, &[("notes.txt", "first\n")]);
    let file = root.join("notes.txt");
    let (bench, cx) = window_of(&root, in_process, cx);
    let tabs = |cx: &mut VisualTestContext| bench.read_with(cx, |b, _| b.main_tab_titles().len());
    let disk = || std::fs::read_to_string(&file).unwrap();
    // The backend of an in-process window lets the document go in the background.
    let let_go = |cx: &mut VisualTestContext| {
        until(cx, "the document is let go", |_| {
            ferris_idea_editor::documents::DocumentRegistry::global()
                .get(&file)
                .is_none()
        })
    };
    let editor = open(&bench, cx, &file);
    typed(cx, "new ");
    assert_eq!(text(&editor, cx), "new first\n");

    // The close button, a middle click and Close in the tab's menu ask, and nothing closes until
    // the answer, however often.
    for way in ["button", "middle", "menu", "menu again"] {
        match way {
            "button" => {
                let at = tab_at(cx, "tab-close");
                cx.simulate_click(at, Modifiers::none());
            }
            "middle" => {
                let at = tab_at(cx, "tab-0");
                cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::none());
                cx.simulate_mouse_up(at, MouseButton::Middle, Modifiers::none());
            }
            _ => {
                let at = tab_at(cx, "tab-0");
                cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
                cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
                cx.run_until_parked();
                bench.update_in(cx, |b, window, cx| {
                    assert!(b.choose_context_item("Close", window, cx));
                });
            }
        }
        cx.run_until_parked();
        let (message, _) = cx
            .pending_prompt()
            .unwrap_or_else(|| panic!("{way}: a question, not a silent close"));
        assert!(message.contains("notes.txt"), "{way}: {message}");
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(tabs(cx), 1, "{way}: Cancel keeps the tab");
        assert_eq!(text(&editor, cx), "new first\n", "{way}");
    }

    // Don't Save: the disk keeps its text and the file opens again as it was saved.
    let close = |cx: &mut VisualTestContext, answer: &str| {
        let at = tab_at(cx, "tab-close");
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
        cx.simulate_prompt_answer(answer);
        until(cx, "the tab closes", |cx| tabs(cx) == 0);
    };
    close(cx, "Don't Save");
    assert_eq!(disk(), "first\n");
    drop(editor);
    let_go(cx);
    let editor = open(&bench, cx, &file);
    until(cx, "the saved text", |cx| text(&editor, cx) == "first\n");

    // The key closes on its second try, and that drops the change as well.
    typed(cx, "gone ");
    for _ in 0..2 {
        assert_eq!(tabs(cx), 1);
        bench.update_in(cx, |b, window, cx| {
            b.menu_action("CloseContent", window, cx)
        });
        cx.run_until_parked();
    }
    assert_eq!(tabs(cx), 0);
    drop(editor);
    let_go(cx);
    let editor = open(&bench, cx, &file);
    until(cx, "the saved text", |cx| text(&editor, cx) == "first\n");

    // Save writes the file and closes the tab.
    typed(cx, "kept ");
    close(cx, "Save");
    until(cx, "the file is saved", |_| disk() == "kept first\n");
    // Without changes the tab closes at once.
    drop(editor);
    open(&bench, cx, &file);
    keys(cx, "escape");
    let at = tab_at(cx, "tab-close");
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(tabs(cx), 0);
    done(&root);
}

#[gpui::test]
fn closing_an_unsaved_tab_asks(cx: &mut TestAppContext) {
    unsaved_tab_asks(false, cx);
}

/// The same in a `local://` window, as every project opens (`SPEC-0317` v17).
#[gpui::test]
fn closing_an_unsaved_tab_asks_in_a_store_window(cx: &mut TestAppContext) {
    unsaved_tab_asks(true, cx);
}
