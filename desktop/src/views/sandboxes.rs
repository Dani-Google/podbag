//! Git snapshot workspaces on the local Podbag engine.

use super::blocks::{self, Buttons};
use super::{TOOLBAR_H, title_bar};
use crate::app::{Desktop, Page};
use crate::dialogs::{AskFor, Dialog, Then};
use crate::icons::Icon;
use podbag_desktop_core::sandbox::{
    Action, Branches, DEFAULT_IMAGE, GitCreate, Status, Summary, branch_name, suggested_name,
};
use podbag_ui::ui::Ui;
use podbag_ui::widgets::button::{self, Kind};
use podbag_ui::widgets::dialog::dialog;
use podbag_ui::widgets::scroll::{ScrollState, scroll_view};
use podbag_ui::widgets::text_field::text_field;
use podbag_ui::winit::keyboard::NamedKey;
use podbag_ui::{Id, Rect, TextInput};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub struct State {
    repo: TextInput,
    reference: String,
    branches: Option<Branches>,
    scanning: bool,
    browsing: bool,
    repo_error: Option<String>,
    advanced: bool,
    name: TextInput,
    image: TextInput,
    filter: TextInput,
    entries: Vec<Summary>,
    error: Option<String>,
    loading: bool,
    loaded: bool,
    refresh_again: bool,
    creating: bool,
    busy: HashSet<String>,
    scroll: ScrollState,
}

impl Default for State {
    fn default() -> Self {
        let mut image = blocks::input(Id::of("sandbox-image"), DEFAULT_IMAGE);
        image.set_content(DEFAULT_IMAGE);
        Self {
            repo: blocks::input(Id::of("sandbox-repo"), ""),
            reference: "HEAD".into(),
            branches: None,
            scanning: false,
            browsing: false,
            repo_error: None,
            advanced: false,
            name: blocks::input(Id::of("sandbox-name"), ""),
            image,
            filter: blocks::input(Id::of("sandbox-filter"), ""),
            entries: Vec::new(),
            error: None,
            loading: false,
            loaded: false,
            refresh_again: false,
            creating: false,
            busy: HashSet::new(),
            scroll: ScrollState::default(),
        }
    }
}

pub fn paint(d: &mut Desktop, ui: &mut Ui, mut r: Rect) {
    title_bar(ui, r.cut_top(TOOLBAR_H), &d.t("nav.sandboxes"));
    if !d.connection.local {
        blocks::text(
            ui,
            r.x + 22.,
            r.y + 18.,
            (r.w - 44.).max(80.),
            &d.t("sandbox.local"),
            ui.theme.ink2,
        );
        return;
    }
    if !d.reachable() {
        super::offline(d, ui, r);
        return;
    }
    if !d.sandboxes.loaded && !d.sandboxes.loading {
        refresh(d);
    }
    let mut scroll = std::mem::take(&mut d.sandboxes.scroll);
    scroll_view(ui, Id::of("sandbox-scroll"), r, &mut scroll, |ui, area| {
        let x = area.x + 22.;
        let w = (area.w - 44.).max(100.);
        let mut y = area.y + 16.;

        y += blocks::card(ui, Id::of("sandbox-form"), x, y, w, |ui, x, y, w| {
            create_form(d, ui, x, y, w)
        }) + 18.;
        y += list_toolbar(d, ui, x, y, w) + 8.;
        if let Some(error) = &d.sandboxes.error {
            y += blocks::text(ui, x, y, w, error, ui.theme.red) + 12.;
        } else if d.sandboxes.entries.is_empty() {
            let key = if d.sandboxes.loading {
                "sandbox.loading"
            } else {
                "sandbox.empty"
            };
            y += blocks::text(ui, x, y, w, &d.t(key), ui.theme.ink2);
        } else {
            let query = d.sandboxes.filter.content().trim().to_lowercase();
            let entries = std::mem::take(&mut d.sandboxes.entries);
            let mut matches = entries
                .iter()
                .filter(|entry| {
                    entry.name.to_lowercase().contains(&query)
                        || entry
                            .git
                            .as_ref()
                            .is_some_and(|git| git.display_ref().to_lowercase().contains(&query))
                })
                .peekable();
            if matches.peek().is_none() {
                let empty = d.tv("empty.search", &[("q", &query)]);
                y += blocks::small(ui, x, y, w, &empty, ui.theme.ink2);
            } else {
                y += blocks::card(ui, Id::of("sandbox-list"), x, y, w, |ui, x, y, w| {
                    let mut cursor = y;
                    for (index, entry) in matches.enumerate() {
                        if index != 0 {
                            ui.p.rounded(Rect::new(x, cursor + 10., w, 1.), 0., ui.theme.line);
                            cursor += 21.;
                        }
                        cursor += sandbox_row(d, ui, x, cursor, w, entry);
                    }
                    cursor - y
                });
            }
            d.sandboxes.entries = entries;
        }
        y - area.y + 10.
    });
    d.sandboxes.scroll = scroll;
}

pub fn row_id(entry: &Summary) -> Id {
    Id::of(("sandbox-row", entry.id.as_str()))
}

fn field(
    ui: &mut Ui,
    input: &mut TextInput,
    label: &str,
    x: f32,
    y: f32,
    w: f32,
    editable: bool,
) -> f32 {
    let label_h = blocks::small(ui, x, y, w, label, ui.theme.ink2) + 6.;
    text_field(ui, input, Rect::new(x, y + label_h, w, 34.), None, editable);
    label_h + 34.
}

fn create_form(d: &mut Desktop, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
    let mut cursor = y + blocks::heading(ui, x, y, w, &d.t("sandbox.new"), 16.) + 14.;
    let editable = !d.sandboxes.creating && !d.sandboxes.browsing && !d.sandboxes.scanning;
    let side_by_side = w >= 650.;
    let branch_w = if side_by_side {
        (w * 0.36).clamp(218., 380.)
    } else {
        w
    };
    let repo_w = if side_by_side { w - branch_w - 14. } else { w };
    let browse = d.t("sandbox.browse");
    let browse_w = button::width(ui, &browse, None, false);
    let repo_y = cursor
        + blocks::small(
            ui,
            x,
            cursor,
            repo_w,
            &d.t("sandbox.repoLabel"),
            ui.theme.ink2,
        )
        + 6.;
    let placeholder = d.t("sandbox.repoPlaceholder");
    d.sandboxes.repo.set_placeholder(&placeholder);
    if text_field(
        ui,
        &mut d.sandboxes.repo,
        Rect::new(x, repo_y, (repo_w - browse_w - 8.).max(50.), 34.),
        None,
        editable,
    ) {
        d.sandboxes.branches = None;
        d.sandboxes.reference = "HEAD".into();
        d.sandboxes.repo_error = None;
    }
    if button::button(
        ui,
        Id::of("sandbox-browse"),
        Rect::new(x + repo_w - browse_w, repo_y, browse_w, 34.),
        &browse,
        None,
        Kind::Normal,
        editable,
    ) {
        browse_repo(d);
    }

    let (branch_x, branch_y) = if side_by_side {
        (x + repo_w + 14., cursor)
    } else {
        (x, repo_y + 46.)
    };
    let branch_y = branch_y
        + blocks::small(
            ui,
            branch_x,
            branch_y,
            branch_w,
            &d.t("sandbox.ref"),
            ui.theme.ink2,
        )
        + 6.;
    let branch = if d.sandboxes.scanning {
        d.t("sandbox.readingBranches")
    } else if d.sandboxes.branches.is_some() {
        branch_name(&d.sandboxes.reference).to_owned()
    } else {
        d.t("sandbox.chooseBranch")
    };
    let repo_is_absolute = Path::new(d.sandboxes.repo.content().trim()).is_absolute();
    if button::button(
        ui,
        Id::of("sandbox-branches"),
        Rect::new(branch_x, branch_y, branch_w, 34.),
        &branch,
        Some(Icon::GitSandbox.id()),
        Kind::Normal,
        editable && repo_is_absolute,
    ) || (editable && repo_is_absolute && ui.key_for(d.sandboxes.repo.id, NamedKey::Enter))
    {
        load_branches(d, true);
    }
    cursor = repo_y.max(branch_y) + 46.;
    if let Some(error) = &d.sandboxes.repo_error {
        cursor += blocks::small(ui, x, cursor, w, error, ui.theme.red) + 8.;
    }

    if d.sandboxes.advanced {
        let suggested = suggested_name(&d.sandboxes.reference, &d.sandboxes.entries);
        d.sandboxes.name.set_placeholder(&suggested);
        let name = d.t("col.name");
        let image = d.t("col.image");
        if w >= 520. {
            let part = (w - 12.) / 2.;
            let left = field(ui, &mut d.sandboxes.name, &name, x, cursor, part, editable);
            let right = field(
                ui,
                &mut d.sandboxes.image,
                &image,
                x + part + 12.,
                cursor,
                part,
                editable,
            );
            cursor += left.max(right) + 10.;
        } else {
            cursor += field(ui, &mut d.sandboxes.name, &name, x, cursor, w, editable) + 8.;
            cursor += field(ui, &mut d.sandboxes.image, &image, x, cursor, w, editable) + 10.;
        }
    }
    let valid = editable
        && d.sandboxes.branches.is_some()
        && !d.sandboxes.image.content().trim().is_empty();
    let label = if d.sandboxes.creating {
        "sandbox.creating"
    } else {
        "sandbox.create"
    };
    let mut buttons = Buttons::new(x, cursor, w);
    if buttons.add(
        ui,
        Id::of("sandbox-create"),
        &d.t(label),
        Some(Icon::Plus),
        Kind::Primary,
        valid,
    ) {
        create(d);
    }
    if buttons.add(
        ui,
        Id::of("sandbox-options"),
        &d.t("sandbox.options"),
        None,
        Kind::Normal,
        editable,
    ) {
        d.sandboxes.advanced = !d.sandboxes.advanced;
    }
    cursor - y + buttons.height(cursor)
}

fn list_toolbar(d: &mut Desktop, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
    let refresh_label = d.t("action.refresh");
    let refresh_w = button::width(ui, &refresh_label, Some(Icon::Refresh.id()), false);
    let count = d.sandboxes.entries.len().to_string();
    let title = d.tv("sandbox.workspaces", &[("count", &count)]);
    let filter_w = (w * 0.28).clamp(135., 260.);
    let filter_x = x + w - refresh_w - filter_w - 8.;
    let wide = w >= 520.;
    let title_w = if wide {
        (filter_x - x - 8.).max(30.)
    } else {
        w
    };
    let title_h = blocks::heading(ui, x + 1., y + 5., title_w, &title, 15.);
    let tools_y = if wide { y } else { y + title_h + 9. };
    let filter_x = if wide { filter_x } else { x };
    let filter_w = if wide {
        filter_w
    } else {
        (w - refresh_w - 8.).max(55.)
    };
    let placeholder = d.t("search.placeholder");
    d.sandboxes.filter.set_placeholder(&placeholder);
    text_field(
        ui,
        &mut d.sandboxes.filter,
        Rect::new(filter_x, tools_y, filter_w, 32.),
        Some(Icon::Search.id()),
        true,
    );
    if button::button(
        ui,
        Id::of("sandbox-refresh"),
        Rect::new(x + w - refresh_w, tools_y, refresh_w, 32.),
        &refresh_label,
        Some(Icon::Refresh.id()),
        Kind::Normal,
        !d.sandboxes.loading,
    ) {
        refresh(d);
    }
    title_h.max(tools_y - y + 32.)
}

fn browse_repo(d: &mut Desktop) {
    let session = d.session;
    let title = d.t("sandbox.repoLabel");
    let path = PathBuf::from(d.sandboxes.repo.content().trim());
    d.sandboxes.browsing = true;
    blocks::spawn(
        d,
        move |_| {
            let mut pick = rfd::FileDialog::new().set_title(title);
            if path.is_dir() {
                pick = pick.set_directory(path);
            }
            pick.pick_folder()
        },
        move |d, path| {
            if d.session != session {
                return;
            }
            d.sandboxes.browsing = false;
            if let Some(path) = path {
                d.sandboxes.repo.set_content(&path.to_string_lossy());
                d.sandboxes.branches = None;
                load_branches(d, false);
            }
        },
    );
}

fn load_branches(d: &mut Desktop, picker: bool) {
    if d.sandboxes.scanning {
        return;
    }
    let repo = PathBuf::from(d.sandboxes.repo.content().trim());
    let session = d.session;
    d.sandboxes.scanning = true;
    d.sandboxes.repo_error = None;
    blocks::spawn(
        d,
        move |api| api.sandbox_branches(session, &repo),
        move |d, result| {
            if d.session != session {
                return;
            }
            d.sandboxes.scanning = false;
            match result {
                Ok(branches) => {
                    if d.sandboxes.branches.is_none() {
                        let current = branches.current.as_deref().unwrap_or("HEAD");
                        d.sandboxes.reference = Branches::git_ref(current);
                    }
                    d.sandboxes.branches = Some(branches);
                    if picker && d.page == Page::Sandboxes && d.dialog.is_none() {
                        d.open_dialog(Dialog::SandboxBranch(Box::new(BranchPicker::new(d))));
                    }
                }
                Err(error) => {
                    d.sandboxes.branches = None;
                    d.sandboxes.repo_error = Some(error);
                }
            }
        },
    );
}

pub const BRANCH_SEARCH: Id = Id(0x7362_6272_616e_6368);

pub struct BranchPicker {
    filter: TextInput,
    scroll: ScrollState,
}

impl BranchPicker {
    fn new(d: &Desktop) -> Self {
        Self {
            filter: blocks::input(BRANCH_SEARCH, &d.t("sandbox.refPlaceholder")),
            scroll: ScrollState::default(),
        }
    }
}

pub fn paint_branch_picker(d: &mut Desktop, ui: &mut Ui, picker: &mut BranchPicker) -> bool {
    let Some(branches) = &d.sandboxes.branches else {
        return true;
    };
    let title = d.t("sandbox.chooseBranch");
    let custom = d.t("sandbox.customRef");
    let empty = d.t("sandbox.noMatchingBranches");
    let mut chosen = None;
    let outside = dialog(ui, Id::of("sandbox-branch-dialog"), 500., |ui, r| {
        let mut y = r.y + blocks::heading(ui, r.x, r.y, r.w, &title, 17.) + 12.;
        let changed = text_field(
            ui,
            &mut picker.filter,
            Rect::new(r.x, y, r.w, 34.),
            Some(Icon::Search.id()),
            true,
        );
        if changed {
            picker.scroll = ScrollState::default();
        }
        y += 44.;
        let text = picker.filter.content().trim();
        let search = text.to_lowercase();
        let refs: Vec<_> = branches
            .choices()
            .filter(|branch| branch.to_lowercase().contains(&search))
            .collect();
        if ui.key_for(BRANCH_SEARCH, NamedKey::Enter) {
            chosen = match refs.as_slice() {
                [first, ..] => Some(Branches::git_ref(first)),
                [] if !text.is_empty() => Some(text.into()),
                _ => None,
            };
        }
        if refs.is_empty() {
            y += blocks::small(ui, r.x, y, r.w, &empty, ui.theme.ink2) + 8.;
        } else {
            let height = (refs.len() as f32 * 36.).min(210.);
            scroll_view(
                ui,
                Id::of("sandbox-branch-list"),
                Rect::new(r.x, y, r.w, height),
                &mut picker.scroll,
                |ui, area| {
                    for (i, branch) in refs.iter().enumerate() {
                        let icon = if *branch == branch_name(&d.sandboxes.reference) {
                            Icon::Check
                        } else {
                            Icon::GitSandbox
                        };
                        if button::button(
                            ui,
                            Id::of(("sandbox-branch", *branch)),
                            Rect::new(area.x, area.y + i as f32 * 36., (area.w - 8.).max(40.), 31.),
                            branch,
                            Some(icon.id()),
                            Kind::Normal,
                            true,
                        ) {
                            chosen = Some(Branches::git_ref(branch));
                        }
                    }
                    refs.len() as f32 * 36.
                },
            );
            y += height + 8.;
        }
        if !text.is_empty() && !refs.contains(&text) {
            let w = button::width(ui, &custom, None, false);
            if button::button(
                ui,
                Id::of("sandbox-custom-ref"),
                Rect::new(r.x, y, w, 32.),
                &custom,
                None,
                Kind::Normal,
                true,
            ) {
                chosen = Some(text.into());
            }
            y += 34.;
        }
        y - r.y
    });
    if let Some(reference) = chosen {
        d.sandboxes.reference = reference;
        return true;
    }
    outside
}

fn sandbox_row(d: &mut Desktop, ui: &mut Ui, x: f32, y: f32, w: f32, entry: &Summary) -> f32 {
    let status = d.t(&format!("sandbox.{}", entry.status.name()));
    let source = entry.git.as_ref().map_or_else(
        || d.t("sandbox.directory"),
        |git| {
            if git.display_ref() == git.short_commit() {
                git.short_commit().to_string()
            } else {
                format!("{} · {}", git.display_ref(), git.short_commit())
            }
        },
    );
    let details = format!("{source}  ·  {}", entry.image);
    let compact = w >= 720.;
    let details_w = if compact { w - 365. } else { w };
    let (color, background) = if entry.status == Status::Running {
        (ui.theme.green, ui.theme.green_soft)
    } else {
        (ui.theme.ink2, ui.theme.gray_soft)
    };
    let size = ui.style().with_size(12.).weight(600);
    let badge_w = ui.text(&status, size).width + 15.;
    let badge = Rect::new(x, y, badge_w, 22.);
    ui.p.rounded(badge, 9., background);
    ui.p.label(badge.inset(7., 0., 5., 0.), &status, size, color);
    let mut cursor = y
        + blocks::heading(
            ui,
            x + badge_w + 9.,
            y + 1.,
            (details_w - badge_w - 9.).max(45.),
            &entry.name,
            15.,
        )
        .max(22.)
        + 4.;
    cursor += blocks::small(ui, x, cursor, details_w, &details, ui.theme.ink2) + 6.;

    let id = row_id(entry);
    let enabled = !d.sandboxes.busy.contains(&entry.id);
    let buttons_y = if compact { y + 5. } else { cursor };
    let mut buttons = Buttons::new(
        x + if compact { details_w + 11. } else { 0. },
        buttons_y,
        if compact { w - details_w - 11. } else { w },
    );
    let (key, icon, action) = if entry.status.active() {
        ("action.stop", Icon::Stop, Action::Stop)
    } else {
        ("action.start", Icon::Start, Action::Start)
    };
    if buttons.add(
        ui,
        id.with(key),
        &d.t(key),
        Some(icon),
        Kind::Normal,
        enabled,
    ) {
        act(d, entry.id.clone(), action);
    }
    if entry.status == Status::Running
        && buttons.add(
            ui,
            id.with("shell"),
            &d.t("action.shell"),
            Some(Icon::Shell),
            Kind::Normal,
            enabled,
        )
    {
        d.open_shell(&entry.id);
    }
    if entry.git.is_some()
        && buttons.add(
            ui,
            id.with("patch"),
            &d.t("sandbox.savePatch"),
            Some(Icon::Import),
            Kind::Normal,
            enabled,
        )
    {
        ask_patch(d, entry);
    }
    if !entry.status.active()
        && buttons.add(
            ui,
            id.with("remove"),
            &d.t("action.remove"),
            Some(Icon::Remove),
            Kind::Normal,
            enabled,
        )
    {
        d.open_dialog(Dialog::confirm(
            &d.tr,
            d.tv("sandbox.removeConfirm", &[("name", &entry.name)]),
            None,
            Then::RemoveSandbox {
                session: d.session,
                id: entry.id.clone(),
            },
        ));
    }
    (cursor - y).max(buttons_y - y + buttons.height(buttons_y))
}

pub fn refresh(d: &mut Desktop) {
    if !d.connection.local || !d.reachable() {
        return;
    }
    if d.sandboxes.loading {
        d.sandboxes.refresh_again = true;
        return;
    }
    d.sandboxes.loading = true;
    let session = d.session;
    blocks::spawn(
        d,
        move |api| api.sandbox_list(session),
        move |d, result| {
            if d.session != session {
                return;
            }
            d.sandboxes.loading = false;
            d.sandboxes.loaded = true;
            d.sandboxes.error = match result {
                Ok(entries) => {
                    d.sandboxes.entries = entries;
                    None
                }
                Err(error) => Some(error),
            };
            if std::mem::take(&mut d.sandboxes.refresh_again) {
                refresh(d);
            }
        },
    );
}

fn create(d: &mut Desktop) {
    let name = d.sandboxes.name.content().trim();
    let spec = GitCreate {
        name: if name.is_empty() {
            suggested_name(&d.sandboxes.reference, &d.sandboxes.entries)
        } else {
            name.into()
        },
        image: d.sandboxes.image.content().trim().to_string(),
        repo: PathBuf::from(d.sandboxes.repo.content().trim()),
        reference: d.sandboxes.reference.clone(),
    };
    let session = d.session;
    d.sandboxes.creating = true;
    blocks::spawn(
        d,
        move |api| api.sandbox_create(session, &spec),
        move |d, result| {
            if d.session != session {
                return;
            }
            d.sandboxes.creating = false;
            match result {
                Ok(()) => {
                    d.sandboxes.name.set_content("");
                    refresh(d);
                }
                Err(error) => d.toasts.push(error, true),
            }
        },
    );
}

pub fn act(d: &mut Desktop, id: String, action: Action) {
    if !d.connection.local || !d.sandboxes.busy.insert(id.clone()) {
        return;
    }
    let session = d.session;
    let target = id.clone();
    blocks::spawn(
        d,
        move |api| api.sandbox_action(session, &target, &action),
        move |d, result| {
            if d.session != session {
                return;
            }
            d.sandboxes.busy.remove(&id);
            if let Err(error) = result {
                d.toasts.push(error, true);
            }
            refresh(d);
        },
    );
}

fn ask_patch(d: &mut Desktop, entry: &Summary) {
    let name = format!("{}.patch", entry.name);
    let default = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .map(|path| path.join(&name))
        .unwrap_or_default();
    d.open_dialog(Dialog::ask(
        d.t("sandbox.savePatch"),
        d.t("sandbox.patchPath"),
        &default.to_string_lossy(),
        &name,
        d.t("action.save"),
        AskFor::SandboxPatch {
            session: d.session,
            id: entry.id.clone(),
        },
    ));
}

pub fn browse_patch(d: &Desktop, session: u64, id: String, path: PathBuf) {
    let title = d.t("sandbox.savePatch");
    blocks::spawn(
        d,
        move |_| {
            let mut dialog = rfd::FileDialog::new()
                .set_title(title)
                .add_filter("Git patch", &["patch"]);
            if let Some(directory) = path.parent().filter(|path| path.is_dir()) {
                dialog = dialog.set_directory(directory);
            }
            if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                dialog = dialog.set_file_name(name);
            }
            dialog.save_file()
        },
        move |d, picked| {
            if d.session != session {
                return;
            }
            if let Some(Dialog::Ask {
                input,
                working,
                then: AskFor::SandboxPatch { id: active, .. },
                ..
            }) = &mut d.dialog
                && *active == id
            {
                *working = false;
                if let Some(path) = picked {
                    input.set_content(&path.to_string_lossy());
                }
            }
        },
    );
}
