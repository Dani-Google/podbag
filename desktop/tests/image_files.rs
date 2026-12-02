//! Selection in the Files tab follows the stored object's image membership.

use podbag_desktop::views::{detail, image_files, image_layers};
use podbag_desktop::{Desktop, Msg, Options};
use podbag_desktop_core::{Backend, mock};
use podbag_ui::testing::Harness;
use podbag_ui::ui::UiView;

#[test]
fn file_selection_shows_shared_and_exclusive_owners() {
    podbag_desktop::icons::install();
    let (api, events) = Backend::mock(
        mock::Options {
            instant: true,
            ..Default::default()
        },
        || {},
    );
    let mut h = Harness::new(
        UiView::new(Desktop::new(api, events, Options::inline())),
        1200.,
        800.,
    );
    h.message(Msg::Wake);
    h.view_mut().app.command("detail images 0");
    h.repaint();
    h.click_id(detail::TABS.with(3usize));
    h.message(Msg::Wake);
    h.repaint();
    assert!(h.shows("Files: 2"));
    assert!(h.shows("Images sharing this file: 2"));
    assert!(h.shows("Source layer 1 of 2"));
    assert!(h.shows("COPY rootfs /"));
    let images = &h.view().app.lists.images;
    let selected = &h.view().app.detail.as_ref().unwrap().id;
    let peer_name = images.iter().find(|i| &i.id != selected).unwrap().name();
    assert!(h.shows(&peer_name));
    h.click_id(image_files::FILES.with(("row", 1usize)));
    assert!(h.shows("Only this image uses this file."));
    assert!(!h.shows(&peer_name));
    assert!(h.shows("Source layer 2 of 2"));
    assert!(h.shows("COPY os-release /etc/os-release"));
    h.click_id(image_files::REFRESH);
    h.message(Msg::Wake);
    h.repaint();
    assert!(h.shows("Only this image uses this file."));
    h.click_id(image_files::FILES.with("source-layer"));
    h.message(Msg::Wake);
    h.repaint();
    assert!(h.shows("Layer 2 of 2"), "{:?}", h.texts());
    assert!(h.shows("/etc/os-release"));
    assert!(h.shows("Modified"));
    assert!(!h.shows("/bin/sh"));
    h.click_id(image_layers::LAYERS.with(("row", 0usize)));
    assert!(h.shows("Layer 1 of 2"));
    assert!(h.shows("Added"));
    assert!(!h.shows("Modified"));
    assert!(h.shows("/bin/sh"));
    h.view_mut()
        .app
        .engine
        .as_mut()
        .unwrap()
        .image_layer_changes = false;
    h.view_mut().app.command("detail images 0");
    h.repaint();
    assert!(h.hitbox(detail::TABS.with(3usize)).is_some());
    assert!(h.hitbox(detail::TABS.with(4usize)).is_none());
    h.view_mut().app.engine.as_mut().unwrap().image_files = false;
    h.view_mut().app.command("detail images 0");
    h.repaint();
    assert!(h.hitbox(detail::TABS.with(3usize)).is_none());
    h.view_mut().app.command("detail containers 0");
    h.repaint();
    assert!(h.hitbox(detail::TABS.with(3usize)).is_none());
}
