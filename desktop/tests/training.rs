//! The Training page and its sidebar group: searching the modules, the practice items
//! under Training, and the mark that a practice session is in progress, on the mock
//! backend through the headless harness.

use podbag_desktop::views::training;
use podbag_desktop::{Desktop, Msg, Options, Page, shell};
use podbag_desktop_core::Backend;
use podbag_desktop_core::mock::Options as MockOptions;
use podbag_ui::testing::Harness;
use podbag_ui::ui::UiView;
use podbag_ui::{Id, Rect};
use std::time::{Duration, Instant};

type H = Harness<UiView<Desktop>>;

fn window() -> H {
    podbag_desktop::icons::install();
    let opts = MockOptions {
        instant: true,
        all_features: true,
        ..MockOptions::default()
    };
    let (backend, events) = Backend::mock(opts, || {});
    let app = Desktop::new(backend, events, Options::inline());
    // The app's own fonts: whether "In progress" fits depends on real text widths.
    let fonts = podbag_ui::load_fonts();
    let mut h = Harness::with_fonts(UiView::new(app), 1200., 900., fonts);
    wake(&mut h);
    h
}

fn wake(h: &mut H) {
    h.message(Msg::Wake);
}

/// A preview command, then the frame it leads to.
fn run(h: &mut H, line: &str) {
    h.view_mut().app.command(line);
    wake(h);
    h.repaint();
}

// ---- search ----

#[test]
fn search_shows_only_matching_modules() {
    let mut h = window();
    run(&mut h, "training search logs");
    assert!(h.shows("Podbag Training · Recover a web server with logs"));
    // The sidebar keeps every module; the cards are filtered.
    assert!(!h.shows("Podbag Training · Keep files across containers"));
    assert!(h.shows("1 of 5 modules match “logs”"));
}

#[test]
fn a_step_match_names_the_step() {
    let mut h = window();
    run(&mut h, "training search training-data");
    assert!(h.shows("Podbag Training · Keep files across containers"));
    assert!(h.shows("Match · Create the volume in the CLI"));
    assert!(h.shows("podbag volume create training-data"));
}

#[test]
fn no_match_shows_the_empty_text() {
    let mut h = window();
    run(&mut h, "training search zzzz");
    assert!(h.shows("Nothing matches “zzzz”."));
    assert!(!h.shows("Podbag Training · Recover a web server with logs"));
}

#[test]
fn korean_window_finds_english_words() {
    let mut h = window();
    run(&mut h, "lang ko");
    run(&mut h, "training search Recover");
    assert!(h.shows("로그로 웹 서버 장애 해결하기"));
    assert!(h.shows("‘Recover’와 일치하는 모듈 1개 · 전체 5개"));
    assert!(h.hitbox(training::SEARCH).is_some());
}

#[test]
fn the_lesson_is_found_too() {
    let mut h = window();
    run(&mut h, "training lesson");
    run(&mut h, "training search http api");
    // The card's title; the sidebar item reads "My HTTP API" without "Lab ·".
    assert!(h.shows("Lab · My HTTP API"));
    assert!(h.shows("1 of 6 modules match “http api”"));
    assert!(!h.shows("Podbag Training · Recover a web server with logs"));
}

#[test]
fn no_search_box_in_a_module() {
    let mut h = window();
    run(&mut h, "training search logs");
    assert!(h.hitbox(training::SEARCH).is_some());
    run(&mut h, "training web-basics");
    assert!(h.hitbox(training::SEARCH).is_none());
}

// ---- the sidebar ----

fn at(h: &H, id: Id) -> Rect {
    h.hitbox(id).expect("the item is drawn")
}

#[test]
fn practice_items_sit_under_training() {
    let mut h = window();
    run(&mut h, "nav training");
    h.view_mut().app.training.expanded = true;
    h.repaint();
    let training = at(&h, shell::nav_id(Page::Training));
    let containers = at(&h, shell::nav_id(Page::LabContainers));
    let volumes = at(&h, shell::nav_id(Page::LabVolumes));
    assert!(training.y < containers.y && containers.y < volumes.y);
    assert!(containers.x > training.x, "indented under Training");
    // Above the module list, so 27 modules do not push them down.
    let first = at(&h, training::module_nav_id("container-basics"));
    assert!(volumes.y < first.y);
}

#[test]
fn practice_items_show_when_modules_are_folded() {
    let mut h = window();
    h.view_mut().app.training.expanded = false;
    h.repaint();
    assert!(h.hitbox(shell::nav_id(Page::LabVolumes)).is_some());
    h.click_id(shell::nav_id(Page::LabContainers));
    wake(&mut h);
    assert_eq!(h.view().app.page, Page::LabContainers);
}

#[test]
fn rail_keeps_practice_items() {
    let mut h = window();
    h.resize(700., 900.);
    h.repaint();
    let training = at(&h, shell::nav_id(Page::Training));
    let containers = at(&h, shell::nav_id(Page::LabContainers));
    assert!(containers.y > training.y);
    assert!(h.hitbox(shell::nav_id(Page::LabVolumes)).is_some());
}

// ---- a practice session in progress ----

/// The terminal starts a session of `id` (`podbag lab start <id>`) and does `steps` of
/// its terminal steps.
fn start(h: &H, id: &str, steps: usize) {
    let api = h.view().app.api.clone();
    api.practice("start", None, Some(id), false, false).unwrap();
    for _ in 0..steps {
        api.practice("advance", None, None, false, true).unwrap();
    }
}

/// The window's check for a running session, and the frame after it.
fn check(h: &mut H) {
    training::check_live(&mut h.view_mut().app);
    wake(h);
    h.repaint();
}

#[test]
fn in_progress_shows_on_another_page() {
    let mut h = window();
    run(&mut h, "lang ko");
    // The widest sidebar: the pill fits whatever the platform's fonts.
    h.view_mut().app.set_sidebar_width(360.);
    start(&h, "web-service-recovery", 1);
    check(&mut h);
    run(&mut h, "nav containers");
    assert!(h.shows("진행 중"));
}

#[test]
fn no_session_no_mark() {
    let mut h = window();
    run(&mut h, "lang ko");
    check(&mut h);
    run(&mut h, "nav containers");
    assert!(!h.shows("진행 중"));
    assert!(training::running_module(&h.view().app).is_none());
}

#[test]
fn the_card_counts_steps() {
    let mut h = window();
    start(&h, "web-service-recovery", 1);
    run(&mut h, "nav training");
    wake(&mut h);
    h.repaint();
    assert!(h.shows("In progress · 2/10"));
}

#[test]
fn ending_the_lab_clears_the_mark() {
    let mut h = window();
    run(&mut h, "lang ko");
    run(&mut h, "training lesson");
    run(&mut h, "labs start");
    check(&mut h);
    run(&mut h, "nav containers");
    assert!(h.shows("진행 중"));
    run(&mut h, "labs end");
    check(&mut h);
    assert!(!h.shows("진행 중"));
}

#[test]
fn long_words_fall_back_to_a_dot() {
    let mut h = window();
    // The narrowest sidebar: "In progress" does not fit beside "Training".
    h.view_mut().app.set_sidebar_width(160.);
    start(&h, "web-service-recovery", 1);
    check(&mut h);
    run(&mut h, "nav containers");
    assert!(!h.shows("In progress"));
    let row = at(&h, shell::nav_id(Page::Training));
    assert!(dot_in(&h, row).is_some(), "a dot on the Training row");
}

/// The green dot drawn in `row`, if any: a 7 × 7 quad.
fn dot_in(h: &H, row: Rect) -> Option<Rect> {
    h.scene()
        .layers
        .iter()
        .flat_map(|l| &l.quads)
        .map(|q| q.rect)
        .find(|r| {
            r.w == 7. && r.h == 7. && r.x > row.x && r.y >= row.y && r.y + r.h <= row.y + row.h
        })
}

#[test]
fn a_dot_does_not_cover_the_label() {
    let mut h = window();
    start(&h, "web-service-recovery", 1);
    run(&mut h, "nav training");
    check(&mut h);
    let row = at(&h, training::module_nav_id("web-service-recovery"));
    let dot = dot_in(&h, row).expect("a dot on the running module");
    let label = h
        .scene()
        .layers
        .iter()
        .flat_map(|l| &l.texts)
        .find(|t| t.x > row.x + 20. && t.y >= row.y && t.y < row.y + row.h)
        .expect("the module's label");
    let right = label.x + label.layout.width;
    assert!(
        right <= dot.x - 2.,
        "label ends at {right}, dot at {}",
        dot.x
    );
}

#[test]
fn opening_training_checks_at_once() {
    // The window opens on Containers: its next check is a minute away.
    let mut h = window();
    start(&h, "web-basics", 0);
    run(&mut h, "nav training");
    wake(&mut h);
    let app = &h.view().app;
    assert_eq!(training::running_module(app).as_deref(), Some("web-basics"));
    let due = app.training.live_at.expect("a next check");
    assert!(
        due <= Instant::now() + Duration::from_secs(6),
        "checks every 5 s here"
    );
}

#[test]
fn opening_a_practice_page_checks_at_once() {
    let mut h = window();
    start(&h, "web-basics", 0);
    run(&mut h, "nav lab-containers");
    wake(&mut h);
    assert!(training::running_module(&h.view().app).is_some());
}

#[test]
fn the_next_check_clears_an_ended_session() {
    let mut h = window();
    run(&mut h, "lang ko");
    let api = h.view().app.api.clone();
    api.practice("start", None, Some("container-basics"), false, false)
        .unwrap();
    check(&mut h);
    run(&mut h, "nav containers");
    assert!(h.shows("진행 중"));
    let due = h.view().app.training.live_at.expect("a next check");
    assert!(
        due >= Instant::now() + Duration::from_secs(50),
        "a minute on Containers"
    );
    // container-basics to its end: run in the CLI, stop in Desktop, check, exit.
    api.practice("advance", None, None, true, false).unwrap();
    let s = api.practice("status", None, None, true, false).unwrap();
    let session = s["session"].as_str().unwrap().to_string();
    let id = s["containers"][0]["Id"].as_str().unwrap().to_string();
    api.practice("stop", Some(&session), Some(&id), true, false)
        .unwrap();
    api.practice("advance", None, None, true, false).unwrap();
    api.practice("advance", None, None, true, false).unwrap();
    // The timer's check, not a direct one.
    let now = Instant::now();
    h.view_mut().app.training.live_at = Some(now);
    training::tick(&mut h.view_mut().app, now);
    wake(&mut h);
    h.repaint();
    assert!(!h.shows("진행 중"));
}
