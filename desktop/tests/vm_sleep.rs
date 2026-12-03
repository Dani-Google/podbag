//! The VM's sleep mode on the mock backend: the VM powered off when idle (`standby`), and
//! the window says "Sleep mode" where it shows the VM's state, without waking the VM.

use podbag_desktop::views::settings;
use podbag_desktop::{Desktop, Msg, Options, Page, shell};
use podbag_desktop_core::mock::{Options as MockOptions, Scenario};
use podbag_desktop_core::{Backend, Event};
use podbag_ui::Id;
use podbag_ui::testing::Harness;
use podbag_ui::ui::UiView;

type H = Harness<UiView<Desktop>>;

/// The window on Containers.
fn window(scenario: Scenario, language: &str) -> H {
    podbag_desktop::icons::install();
    let opts = MockOptions {
        instant: true,
        scenario,
        language: Some(language.into()),
        ..MockOptions::default()
    };
    let (backend, events) = Backend::mock(opts, || {});
    let app = Desktop::new(backend, events, Options::inline());
    let mut h = Harness::new(UiView::new(app), 1200., 1500.);
    h.view_mut().app.go(Page::Containers);
    h.repaint();
    h
}

fn app(h: &H) -> &Desktop {
    &h.view().app
}

fn wake(h: &mut H) {
    h.message(Msg::Wake);
}

#[test]
fn a_sleeping_vm_is_named_on_the_page_and_in_the_sidebar() {
    let mut h = window(Scenario::VmSleeping, "en");
    assert!(!app(&h).reachable());
    assert!(h.shows("The VM is in sleep mode"));
    assert!(h.shows(
        "The VM was idle, so podbag powered it off. The next container command starts it \
         again. Start it now to see your containers."
    ));
    assert!(!h.shows("The VM is off"), "that is the stopped VM's page");
    assert!(h.shows("Sleep mode"), "the VM's card in the sidebar");
    assert!(!h.shows("Standby"));
    assert_eq!(shell::engine_state(app(&h)).1, "VM in sleep mode");
    assert!(
        h.shows("Start VM") && !h.shows("Stop VM"),
        "the card starts it"
    );
    // Start VM wakes it.
    h.click_id(Id::of("offline-start"));
    assert!(app(&h).reachable() && app(&h).loaded);
    assert!(!h.shows("The VM is in sleep mode") && !h.shows("Sleep mode"));
}

#[test]
fn a_stopped_vm_keeps_its_own_words() {
    let h = window(Scenario::VmStopped, "en");
    assert!(h.shows("The VM is off") && h.shows("Stopped"));
    assert!(!h.shows("The VM is in sleep mode") && !h.shows("Sleep mode"));
    assert_eq!(shell::engine_state(app(&h)).1, "VM stopped");
}

#[test]
fn settings_say_what_the_sleep_mode_is() {
    let note = "The VM is powered off. The next container command starts it again.";
    let mut h = window(Scenario::VmSleeping, "en");
    h.click_id(shell::nav_id(Page::Settings));
    wake(&mut h);
    h.click_id(settings::section_id("vm"));
    assert!(h.shows("Sleep mode") && h.shows(note));
    // Start wakes it; Stop ends the standby too. A disabled button has no hitbox.
    for action in ["start", "stop"] {
        let id = Id::of(("vm-settings", action));
        assert!(h.hitbox(id).is_some(), "{action}");
    }
    assert!(h.hitbox(Id::of(("vm-settings", "restart"))).is_none());
    // A stopped VM gets no such note: nothing starts it but Start.
    let mut h = window(Scenario::VmStopped, "en");
    h.click_id(shell::nav_id(Page::Settings));
    wake(&mut h);
    h.click_id(settings::section_id("vm"));
    assert!(h.shows("Stopped") && !h.shows(note));
}

#[test]
fn the_sleep_mode_is_named_in_every_language() {
    for (language, state, title) in [
        ("ko", "수면 모드", "VM이 수면 모드예요"),
        ("ja", "スリープモード", "VMはスリープモードです"),
        ("zh-CN", "睡眠模式", "虚拟机处于睡眠模式"),
        ("fil", "Sleep mode", "Naka-sleep mode ang VM"),
        ("es", "Modo de reposo", "La VM está en reposo"),
        ("vi", "Chế độ ngủ", "VM đang ở chế độ ngủ"),
        ("ru", "Спящий режим", "ВМ в спящем режиме"),
    ] {
        let h = window(Scenario::VmSleeping, language);
        assert!(h.shows(state), "{language}: the state");
        assert!(h.shows(title), "{language}: the page's title");
    }
}

#[test]
fn a_vm_that_falls_asleep_is_not_woken_by_the_window() {
    let mut h = window(Scenario::Default, "en");
    assert!(app(&h).reachable());
    let session = app(&h).session;
    app(&h).api.events().send(Event::VmStatus {
        session,
        state: "standby".into(),
    });
    wake(&mut h);
    // A connection would start the VM again: the mock's engine answers when asked.
    assert!(!app(&h).reachable(), "the window asked the engine nothing");
    assert_eq!(
        app(&h).engine.as_ref().and_then(|e| e.vm.as_deref()),
        Some("standby")
    );
    assert!(h.shows("The VM is in sleep mode"));
}
