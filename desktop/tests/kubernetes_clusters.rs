//! The Kubernetes page: the list of clusters, Add, and a cluster that does not answer.

use podbag_desktop::views::{kubernetes as kube, local_kubernetes as local};
use podbag_desktop::{Desktop, Msg, Options, Page, dialogs, shell};
use podbag_desktop_core::Backend;
use podbag_desktop_core::mock::{Calls, Options as MockOptions};
use podbag_ui::testing::Harness;
use podbag_ui::ui::UiView;

type Window = Harness<UiView<Desktop>>;

fn window(calls: &Calls, unreachable: Option<&'static str>) -> Window {
    podbag_desktop::icons::install();
    let opts = MockOptions {
        platform: Some("macos"),
        instant: true,
        calls: calls.clone(),
        kube_unreachable: unreachable,
        ..MockOptions::default()
    };
    let (backend, events) = Backend::mock(opts, || {});
    let app = Desktop::new(backend, events, Options::inline());
    let mut w = Harness::new(UiView::new(app), 1200., 1000.);
    w.click_id(shell::nav_id(Page::Kubernetes));
    settle(&mut w);
    w
}

fn app(w: &Window) -> &Desktop {
    &w.view().app
}

fn settle(w: &mut Window) {
    w.message(Msg::Wake);
    w.repaint();
}

/// The names and states of the listed clusters.
fn listed(w: &Window) -> Vec<(String, String)> {
    kube::clusters(app(w))
        .into_iter()
        .map(|c| (c.name, c.state))
        .collect()
}

/// Click the row of the cluster `name`.
fn open(w: &mut Window, name: &str) {
    let row = kube::clusters(app(w))
        .iter()
        .position(|c| c.name == name)
        .unwrap();
    w.click_id(kube::cluster_row(row));
    settle(w);
}

#[test]
fn the_page_lists_each_cluster_and_whether_it_answers() {
    let calls = Calls::default();
    let w = window(&calls, None);
    assert!(app(&w).dialog.is_none(), "no window opens by itself");
    assert!(w.shows("Clusters"));
    let connected = |name: &str| (name.to_owned(), "Connected".to_owned());
    assert_eq!(
        listed(&w),
        [connected("dev"), connected("staging"), connected("ocp")]
    );
    let current: Vec<bool> = kube::clusters(app(&w)).iter().map(|c| c.current).collect();
    assert_eq!(current, [true, false, false]);
    for text in [
        "dev",
        "staging",
        "ocp",
        "Current context",
        "kubeconfig context",
        "Add cluster",
    ] {
        assert!(w.shows(text), "{text}");
    }
    assert!(w.hitbox(local::OPEN).is_some());
    assert_eq!(calls.of("kube_reach"), ["dev", "staging", "ocp"]);
    assert!(calls.of("kube_list").is_empty(), "no resources are listed");
    assert!(app(&w).kube_counts.is_empty());
}

#[test]
fn add_creates_the_local_cluster_and_lists_it() {
    let calls = Calls::default();
    let mut w = window(&calls, None);
    w.click_id(local::OPEN);
    settle(&mut w);
    assert!(w.shows("Install local Kubernetes"));
    w.click_id(local::CREATE);
    settle(&mut w);
    assert_eq!(calls.of("local_kube_create"), ["true 1 - containerd"]);
    w.click_id(dialogs::CANCEL);
    settle(&mut w);
    assert!(app(&w).dialog.is_none());
    // The list stays: the new cluster is its first row.
    let rows = kube::clusters(app(&w));
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].name, "kind-podbag-test");
    assert!(rows[0].local);
    assert_eq!(rows[0].state, "Connected");
    assert!(w.shows("kind-podbag-test"));
    assert!(w.shows("Local cluster"));
    // Podbag keeps one local cluster: the button manages it.
    assert!(!w.shows("Add cluster"));
    assert!(w.shows("Manage local cluster"));
    // Its row opens its resources.
    w.click_id(kube::cluster_row(0));
    settle(&mut w);
    assert!(w.shows("Context: kind-podbag-test · default"));
}

#[test]
fn a_row_opens_the_resources_and_the_sidebar_item_shows_the_list_again() {
    let calls = Calls::default();
    let mut w = window(&calls, None);
    open(&mut w, "staging");
    assert_eq!(app(&w).kube.context.as_deref(), Some("staging"));
    assert_eq!(calls.of("kube_list"), ["pods staging"]);
    assert!(w.shows("Context: staging · default"));
    assert!(!w.shows("Clusters"));
    assert!(
        w.hitbox(shell::kube_nav_id(podbag_desktop::app::KubeKind::Pods))
            .is_some()
    );

    w.click_id(shell::nav_id(Page::Kubernetes));
    settle(&mut w);
    assert!(w.shows("Clusters"));
    assert_eq!(
        listed(&w)[1],
        ("staging".to_owned(), "Connected".to_owned())
    );
    assert_eq!(
        calls.of("kube_list"),
        ["pods staging"],
        "the list asks no cluster"
    );
    // Back in the history: the resources; forward: the list.
    w.click_id(shell::NAV_BACK);
    settle(&mut w);
    assert!(w.shows("Context: staging · default"));
    w.click_id(shell::NAV_FORWARD);
    settle(&mut w);
    assert!(w.shows("Clusters"));
}

#[test]
fn a_cluster_that_does_not_answer_says_so_and_leads_back_to_the_list() {
    let calls = Calls::default();
    let mut w = window(&calls, Some("staging"));
    let staging = &kube::clusters(app(&w))[1];
    assert_eq!(staging.state, "Not reachable");
    assert!(staging.detail.contains("127.0.0.1:6443 was refused"));
    open(&mut w, "staging");
    assert!(w.shows("Cannot load Kubernetes resources"));
    assert!(w.shows("The cluster does not answer. Start it, or choose another cluster."));
    assert!(w.shows(
        "staging: kubectl (exit status: 1): The connection to the server 127.0.0.1:6443 was refused - did you specify the right host or port?"
    ));
    assert!(
        w.hitbox(local::OPEN).is_some(),
        "the local cluster stays one click away"
    );
    w.click_id(kube::BACK);
    settle(&mut w);
    assert!(w.shows("Clusters"));
    assert_eq!(
        listed(&w)[1],
        ("staging".to_owned(), "Not reachable".to_owned())
    );
    // The other clusters still open.
    open(&mut w, "ocp");
    assert!(app(&w).kube.error.is_none());
    assert!(w.shows("Context: ocp · default"));
}
