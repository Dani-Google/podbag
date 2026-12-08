//! Git snapshot workspaces on the local Podbag engine.

mod guide;
mod quay;

use super::blocks::{self, Buttons};
use super::{TOOLBAR_H, title_bar};
use crate::app::{Desktop, Page};
use crate::dialogs::{AskFor, Dialog, Then};
use crate::icons::Icon;
use podbag_desktop_core::sandbox::{
    Action, Branches, DEFAULT_IMAGE, GitCreate, McpScope, Status, Summary, branch_name,
    suggested_name,
};
use podbag_ui::focus::FocusKind;
use podbag_ui::ui::Ui;
use podbag_ui::widgets::button::{self, IconKind, Kind};
use podbag_ui::widgets::dialog::dialog;
use podbag_ui::widgets::scroll::{ScrollState, scroll_view};
use podbag_ui::widgets::text_field::text_field;
use podbag_ui::winit::keyboard::NamedKey;
use podbag_ui::{CursorIcon, Id, Rect, TextInput};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct State {
    repo: TextInput,
    reference: String,
    branches: Option<Branches>,
    scanning: bool,
    browsing: bool,
    repo_error: Option<String>,
    show_create: bool,
    guide_step: Option<guide::Step>,
    guide_scroll: ScrollState,
    selected: Option<String>,
    advanced: bool,
    name: TextInput,
    image: TextInput,
    filter: TextInput,
    entries: Vec<Summary>,
    error: Option<String>,
    loading: bool,
    loaded: bool,
    refresh_again: bool,
    next_scan: Option<std::time::Instant>,
    creating: Option<(String, Instant)>,
    last_created: Option<(String, Instant)>,
    busy: HashSet<String>,
    scroll: ScrollState,
    list_scroll: ScrollState,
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
            show_create: false,
            guide_step: None,
            guide_scroll: ScrollState::default(),
            selected: None,
            advanced: false,
            name: blocks::input(Id::of("sandbox-name"), ""),
            image,
            filter: blocks::input(Id::of("sandbox-filter"), ""),
            entries: Vec::new(),
            error: None,
            loading: false,
            loaded: false,
            refresh_again: false,
            next_scan: None,
            creating: None,
            last_created: None,
            busy: HashSet::new(),
            scroll: ScrollState::default(),
            list_scroll: ScrollState::default(),
        }
    }
}

impl State {
    pub(crate) fn search_field(&self, guide_seen: bool) -> Option<Id> {
        (guide_seen
            && self.guide_step.is_none()
            && !self.show_create
            && !self.entries.is_empty()
            && self.error.is_none())
        .then_some(self.filter.id)
    }
}

pub fn paint(d: &mut Desktop, ui: &mut Ui, mut r: Rect) {
    let bar = r.cut_top(TOOLBAR_H);
    let title_end = title_bar(ui, bar, &d.t("nav.sandboxes"));
    if !d.settings.sandbox_guide_seen {
        d.sandboxes.guide_step.get_or_insert(guide::Step::Sharing);
    }
    if let Some(step) = d.sandboxes.guide_step {
        guide::paint(d, ui, r, step);
        return;
    }
    let available = d.connection.local && d.reachable();
    if !d.sandboxes.show_create || !available {
        let right = if available {
            bar.right() - 28. - button::width(ui, &d.t("sandbox.new"), Some(Icon::Plus.id()), false)
        } else {
            bar.right() - 20.
        };
        if guide::open_button(d, ui, bar, title_end, right) {
            d.sandboxes.guide_step = Some(guide::Step::Sharing);
            ui.focus(Some(Id::of("sandbox-guide-next")));
            ui.repaint();
            return;
        }
    }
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

    let form = d.sandboxes.show_create;
    let label = d.t(if form { "action.cancel" } else { "sandbox.new" });
    let icon = if form { Icon::Close } else { Icon::Plus };
    let kind = if form { Kind::Normal } else { Kind::Primary };
    let width = button::width(ui, &label, Some(icon.id()), false);
    let control = Rect::new(
        bar.right() - width - 20.,
        bar.y + (bar.h - 34.) / 2.,
        width,
        34.,
    );
    let idle = d.sandboxes.creating.is_none() && !d.sandboxes.scanning && !d.sandboxes.browsing;
    if button::button(
        ui,
        Id::of("sandbox-new"),
        control,
        &label,
        Some(icon.id()),
        kind,
        idle,
    ) {
        d.sandboxes.show_create = !form;
        d.sandboxes.scroll.to_top();
        if !form {
            ui.focus(Some(d.sandboxes.repo.id));
        }
    }

    let mut scroll = std::mem::take(&mut d.sandboxes.scroll);
    scroll_view(ui, Id::of("sandbox-scroll"), r, &mut scroll, |ui, area| {
        let x = area.x + 20.;
        let y = area.y + 18.;
        let w = (area.w - 40.).max(100.);
        let h = if d.sandboxes.show_create {
            blocks::card(ui, Id::of("sandbox-form"), x, y, w, |ui, x, y, w| {
                create_form(d, ui, x, y, w)
            })
        } else {
            workspace(d, ui, x, y, w, r.h)
        };
        h + 36.
    });
    d.sandboxes.scroll = scroll;
}

fn workspace(d: &mut Desktop, ui: &mut Ui, x: f32, y: f32, w: f32, height: f32) -> f32 {
    let entries = std::mem::take(&mut d.sandboxes.entries);
    let split = w >= 720.;
    let list_w = if split && !entries.is_empty() {
        (w * 0.35).clamp(265., 370.)
    } else {
        w
    };
    let mut selected = None;
    let mut list_scroll = std::mem::take(&mut d.sandboxes.list_scroll);
    let list_h = blocks::card(ui, Id::of("sandbox-list"), x, y, list_w, |ui, x, y, w| {
        let refresh_rect = Rect::new(x + w - 30., y, 30., 30.);
        let count = entries.len().to_string();
        let title = d.tv("sandbox.workspaces", &[("count", &count)]);
        let title_h = blocks::heading(ui, x, y + 3., w - 36., &title, 17.);
        if button::icon_button(
            ui,
            Id::of("sandbox-refresh"),
            refresh_rect,
            Icon::Refresh.id(),
            &d.t("action.refresh"),
            IconKind::Plain,
            !d.sandboxes.loading,
        ) {
            refresh(d);
        }
        let mut cy = y + (title_h + 3.).max(30.) + 12.;
        if let Some(error) = &d.sandboxes.error {
            return cy - y + blocks::text(ui, x, cy, w, error, ui.theme.red);
        }
        if entries.is_empty() {
            let label = if d.sandboxes.loading {
                "sandbox.loading"
            } else {
                "sandbox.empty"
            };
            return cy - y + blocks::text(ui, x, cy, w, &d.t(label), ui.theme.ink2);
        }
        d.sandboxes.filter.set_placeholder(&d.t("sandbox.search"));
        if text_field(
            ui,
            &mut d.sandboxes.filter,
            Rect::new(x, cy, w, 34.),
            Some(Icon::Search.id()),
            true,
        ) {
            list_scroll.to_top();
        }
        cy += 44.;
        let query = d.sandboxes.filter.content().trim();
        let search = query.to_lowercase();
        let visible: Vec<_> = entries
            .iter()
            .filter(|entry| {
                entry.name.to_lowercase().contains(&search)
                    || entry.git.as_ref().is_some_and(|git| {
                        git.display_ref().to_lowercase().contains(&search)
                            || git.repo.to_lowercase().contains(&search)
                    })
            })
            .collect();
        selected = visible
            .iter()
            .copied()
            .find(|entry| Some(entry.name.as_str()) == d.sandboxes.selected.as_deref())
            .or_else(|| visible.first().copied());
        if visible.is_empty() {
            let label = d.tv("empty.search", &[("q", query)]);
            return cy - y + blocks::small(ui, x, cy, w, &label, ui.theme.ink2);
        }
        let row_h = 57.;
        let rows_h = visible.len() as f32 * row_h;
        let view_h = (height - (cy - y) - 80.).max(row_h);
        let scroll_rows = split && rows_h > view_h;
        let mut rows = |ui: &mut Ui, area: Rect| {
            let mut cursor = area.y;
            for entry in &visible {
                let active = selected.is_some_and(|item| item.id == entry.id);
                let row = Rect::new(area.x, cursor, area.w, row_h - 3.);
                if workspace_item(d, ui, row, entry, active) {
                    d.sandboxes.selected = Some(entry.name.clone());
                    ui.repaint();
                }
                cursor += row_h;
                if !split && active {
                    cursor +=
                        workspace_detail(d, ui, x + 4., cursor + 12., w - 8., entry, false) + 25.;
                }
            }
            cursor - area.y
        };
        let area = Rect::new(x - 7., cy, w + 14., view_h);
        let used = if scroll_rows {
            scroll_view(
                ui,
                Id::of("sandbox-workspace-rows"),
                area,
                &mut list_scroll,
                |ui, mut r| {
                    r.w -= 9.;
                    rows(ui, r)
                },
            );
            view_h
        } else {
            rows(ui, area)
        };
        cy - y + used
    });
    let mut height = list_h;
    if split && let Some(entry) = selected {
        let detail_x = x + list_w + 14.;
        let detail_h = blocks::card(
            ui,
            Id::of("sandbox-detail"),
            detail_x,
            y,
            w - list_w - 14.,
            |ui, x, y, w| workspace_detail(d, ui, x, y, w, entry, true),
        );
        height = height.max(detail_h);
    }
    d.sandboxes.list_scroll = list_scroll;
    d.sandboxes.entries = entries;
    height
}

fn workspace_item(d: &Desktop, ui: &mut Ui, row: Rect, entry: &Summary, active: bool) -> bool {
    let t = ui.theme;
    let id = row_id(entry);
    if active || ui.hovered(id) {
        ui.p.rounded(row, 7., if active { t.accent_soft } else { t.hover });
    }
    if let Some((name, finished)) = &d.sandboxes.last_created
        && name == &entry.name
    {
        let now = ui.now();
        let elapsed = now.saturating_duration_since(*finished).as_secs_f32();
        if elapsed < 1.2 {
            let opacity = (1.2 - elapsed).min(1.);
            ui.p.rounded(
                Rect::new(row.x + 2., row.y + 8., 3., row.h - 16.),
                1.5,
                t.green.with_alpha(opacity),
            );
            ui.repaint_at(now + Duration::from_millis(40));
        }
    }
    let x = row.x + 11.;
    let status = d.t(&format!("sandbox.{}", entry.status.name()));
    let (fg, bg) = match entry.status {
        Status::Running => (t.green, t.green_soft),
        Status::Paused => (t.amber, t.amber_soft),
        _ => (t.ink2, t.gray_soft),
    };
    let badge_style = ui.style().with_size(12.5).weight(600).line_height(18.);
    let badge_w = (ui.text(&status, badge_style).width + 29.).min(row.w * 0.52);
    let badge_x = row.right() - 9. - badge_w;
    super::pill(ui, badge_x, row.y + 16., &status, fg, bg, badge_w);
    ui.label(
        Rect::new(x, row.y + 5., (badge_x - x - 8.).max(0.), 23.),
        &entry.name,
        ui.style().with_size(14.).weight(600),
        if active { t.accent_text } else { t.ink },
    );
    let mut source = Rect::new(x, row.y + 29., row.w - 22., 18.);
    let reference = if let Some(git) = &entry.git {
        let icon = source.cut_left(18.);
        ui.p.icon(Icon::GitSandbox.id(), icon.center(14., 14.), t.ink2);
        git.display_ref().to_owned()
    } else {
        d.t("sandbox.directory")
    };
    ui.label(source, &reference, ui.style().with_size(12.), t.ink2);
    ui.p.hitbox(row, id, CursorIcon::Pointer);
    ui.focusable(id, FocusKind::Activate, row, 7.);
    ui.clicked(id)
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

fn creation_progress(
    d: &Desktop,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    name: &str,
    started: Instant,
) -> f32 {
    let now = ui.now();
    let elapsed = now.saturating_duration_since(started);
    let timer = format!("{}:{:02}", elapsed.as_secs() / 60, elapsed.as_secs() % 60);
    let timer_style = ui.style().with_size(13.).mono();
    let timer_width = ui.text(&timer, timer_style).width;
    ui.label(
        Rect::new(x + w - timer_width, y, timer_width, 22.),
        &timer,
        timer_style,
        ui.theme.ink2,
    );
    let mut cy =
        y + blocks::heading(
            ui,
            x,
            y,
            w - timer_width - 12.,
            &d.t("sandbox.creating"),
            17.,
        ) + 12.;
    cy += quay::paint(ui, x, cy, w, elapsed.as_secs_f32()) + 10.;
    let style = ui.style().with_size(13.);
    let half = (w - 44.) / 2.;
    let branch = branch_name(&d.sandboxes.reference);
    let branch_width = ui.text(branch, style).width.min(half);
    let name_width = ui.text(name, style).width.min(half);
    ui.p.icon(
        Icon::GitSandbox.id(),
        Rect::new(x, cy + 3., 16., 16.),
        ui.theme.ink2,
    );
    ui.label(
        Rect::new(x + 22., cy, branch_width, 22.),
        branch,
        style,
        ui.theme.ink,
    );
    ui.p.icon(
        Icon::Containers.id(),
        Rect::new(x + w - name_width - 22., cy + 3., 16., 16.),
        ui.theme.ink2,
    );
    ui.label(
        Rect::new(x + w - name_width, cy, name_width, 22.),
        name,
        style,
        ui.theme.ink,
    );
    ui.repaint_at(now + Duration::from_millis(40));
    cy + 22. - y
}

fn create_form(d: &mut Desktop, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
    if let Some((name, started)) = &d.sandboxes.creating {
        return creation_progress(d, ui, x, y, w, name, *started);
    }
    let mut cursor = y + blocks::heading(ui, x, y, w, &d.t("sandbox.new"), 16.) + 14.;
    let editable = !d.sandboxes.browsing && !d.sandboxes.scanning;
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
    let unborn = d
        .sandboxes
        .branches
        .as_ref()
        .is_some_and(|b| b.is_unborn(&d.sandboxes.reference));
    if unborn {
        let branch = branch_name(&d.sandboxes.reference);
        let hint = d.tv("sandbox.firstCommitHint", &[("branch", branch)]);
        cursor += blocks::text(ui, x, cursor, w, &hint, ui.theme.ink2) + 10.;
    }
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
    let mut buttons = Buttons::new(x, cursor, w);
    if buttons.add(
        ui,
        Id::of("sandbox-create"),
        &d.t(if unborn {
            "sandbox.firstCommitCreate"
        } else {
            "sandbox.create"
        }),
        Some(Icon::Plus),
        Kind::Primary,
        valid,
    ) {
        create(d, unborn);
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
    if buttons.add(
        ui,
        Id::of("sandbox-copy-repo-mcp"),
        &d.t("sandbox.copyRepoMcp"),
        Some(Icon::Mcp),
        Kind::Normal,
        editable && d.sandboxes.branches.is_some(),
    ) {
        let repo = d.sandboxes.repo.content().trim();
        let settings = McpScope::Repository(repo).settings(&podbag_desktop_core::podbag_program());
        d.copy(&settings, ui);
    }
    cursor += buttons.height(cursor) + 8.;
    cursor - y + blocks::small(ui, x, cursor, w, &d.t("sandbox.mcpHint"), ui.theme.ink2)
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

fn engine_error(d: &Desktop, error: String) -> String {
    if error.contains("unrecognized subcommand 'branches'")
        || error.contains("unrecognized subcommand 'list'")
    {
        d.t("sandbox.engineUpgrade")
    } else {
        error
    }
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
                    let has_choices = !branches.names.is_empty() || branches.current.is_none();
                    d.sandboxes.branches = Some(branches);
                    if picker && has_choices && d.page == Page::Sandboxes && d.dialog.is_none() {
                        d.open_dialog(Dialog::SandboxBranch(Box::new(BranchPicker::new(d))));
                    }
                }
                Err(error) => {
                    d.sandboxes.branches = None;
                    d.sandboxes.repo_error = Some(engine_error(d, error));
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
                        let selected = *branch == branch_name(&d.sandboxes.reference);
                        let row =
                            Rect::new(area.x, area.y + i as f32 * 36., (area.w - 8.).max(40.), 31.);
                        let id = Id::of(("sandbox-branch", *branch));
                        let t = ui.theme;
                        if selected || ui.hovered(id) {
                            ui.p.rounded(row, 6., if selected { t.accent_soft } else { t.hover });
                        }
                        let ink = if selected { t.accent_text } else { t.ink };
                        let mut content = row.inset(9., 0., 9., 0.);
                        let glyph = content.cut_left(22.);
                        ui.p.icon(Icon::GitSandbox.id(), glyph.center(16., 16.), ink);
                        if selected {
                            let check = content.cut_right(21.);
                            ui.p.icon(Icon::Check.id(), check.center(14., 14.), ink);
                        }
                        ui.label(content, branch, ui.style(), ink);
                        ui.p.hitbox(row, id, CursorIcon::Pointer);
                        ui.focusable(id, FocusKind::Activate, row, 6.);
                        if ui.clicked(id) {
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

fn workspace_detail(
    d: &mut Desktop,
    ui: &mut Ui,
    x: f32,
    y: f32,
    w: f32,
    entry: &Summary,
    heading: bool,
) -> f32 {
    let t = ui.theme;
    let mut cy = y;
    if heading {
        cy += blocks::heading(ui, x, cy, w, &entry.name, 21.) + 16.;
    }

    let id = row_id(entry);
    let enabled = !d.sandboxes.busy.contains(&entry.id);
    let mut actions = Buttons::new(x, cy, w);
    if entry.status == Status::Running
        && actions.add(
            ui,
            id.with("shell"),
            &d.t("action.shell"),
            Some(Icon::Shell),
            Kind::Primary,
            enabled,
        )
    {
        d.open_shell(&entry.id);
    }
    if !entry.status.active()
        && actions.add(
            ui,
            id.with("action.start"),
            &d.t("action.start"),
            Some(Icon::Start),
            Kind::Primary,
            enabled,
        )
    {
        act(d, entry.id.clone(), Action::Start);
    }
    if actions.add(
        ui,
        id.with("copy-mcp"),
        &d.t("sandbox.copyMcp"),
        Some(Icon::Mcp),
        Kind::Normal,
        enabled,
    ) {
        let settings = McpScope::Workspace(entry).settings(&podbag_desktop_core::podbag_program());
        d.copy(&settings, ui);
    }
    if entry.git.is_some()
        && actions.add(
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
    if entry.status.active()
        && actions.add(
            ui,
            id.with("action.stop"),
            &d.t("action.stop"),
            Some(Icon::Stop),
            Kind::Normal,
            enabled,
        )
    {
        act(d, entry.id.clone(), Action::Stop);
    }
    if !entry.status.active()
        && actions.add(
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
    cy += actions.height(cy) + 8.;
    cy += blocks::small(ui, x, cy, w, &d.t("sandbox.mcpHint"), t.ink2) + 14.;
    ui.p.fill(Rect::new(x, cy, w, 1.), t.line);
    cy += 17.;
    let mut rows = Vec::new();
    if let Some(git) = &entry.git {
        rows.push(super::field(d.t("sandbox.repoLabel"), &git.repo, false));
        let mut reference = super::field(d.t("sandbox.ref"), git.display_ref(), true);
        reference.icon = Some(Icon::GitSandbox);
        rows.push(reference);
        rows.push(super::field(d.t("sandbox.baseCommit"), &git.commit, true));
    }
    rows.push(super::field(d.t("col.image"), &entry.image, true));
    cy - y + super::fields(ui, id.with("fields"), x, cy, w, &rows, &d.t("detail.none"))
}

pub fn next_due(d: &Desktop) -> Option<std::time::Instant> {
    (d.page == Page::Sandboxes && d.connection.local && d.reachable() && !d.sandboxes.show_create)
        .then_some(d.sandboxes.next_scan)
        .flatten()
}

pub fn tick(d: &mut Desktop, now: std::time::Instant) -> bool {
    if next_due(d).is_some_and(|at| at <= now) {
        refresh(d);
        return true;
    }
    false
}

pub fn refresh(d: &mut Desktop) {
    if !d.connection.local || !d.reachable() {
        return;
    }
    if d.sandboxes.loading {
        d.sandboxes.refresh_again = true;
        return;
    }
    d.sandboxes.next_scan = None;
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
                    if entries.iter().any(|s| s.status == Status::Running) {
                        d.sandboxes.next_scan =
                            Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
                    }
                    d.sandboxes.entries = entries;
                    None
                }
                Err(error) => Some(engine_error(d, error)),
            };
            if std::mem::take(&mut d.sandboxes.refresh_again) {
                refresh(d);
            }
        },
    );
}

fn create(d: &mut Desktop, first_commit: bool) {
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
    let created_name = spec.name.clone();
    d.sandboxes.creating = Some((created_name.clone(), Instant::now()));
    blocks::spawn(
        d,
        move |api| {
            spec.validate()?;
            if first_commit {
                // Recheck the engine and the branch before changing the local repository.
                let branches = api.sandbox_branches(session, &spec.repo)?;
                if !branches.is_unborn(&spec.reference) {
                    return Err("The branch changed. Select the branch again.".into());
                }
                podbag_desktop_core::initial_commit::create(&spec.repo, &spec.reference)?;
            }
            api.sandbox_create(session, &spec)
        },
        move |d, result| {
            if d.session != session {
                return;
            }
            d.sandboxes.creating = None;
            match result {
                Ok(()) => {
                    d.sandboxes.name.set_content("");
                    d.sandboxes.last_created = Some((created_name.clone(), Instant::now()));
                    d.sandboxes.selected = Some(created_name);
                    d.sandboxes.show_create = false;
                    d.sandboxes.filter.set_content("");
                    d.sandboxes.scroll.to_top();
                    refresh(d);
                }
                Err(error) => {
                    d.toasts.push(error, true);
                    if first_commit {
                        // Creation can fail after the commit succeeded. Retry from the actual ref.
                        load_branches(d, false);
                    }
                }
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
