//! Files in the selected image's merged tree and the images using the same store object.

use std::sync::Arc;

use podbag_desktop_core::{ImageFiles, Kind};
use podbag_ui::focus::FocusKind;
use podbag_ui::ui::Ui;
use podbag_ui::widgets::button::{self, IconKind};
use podbag_ui::widgets::scroll::{ScrollState, scroll_view};
use podbag_ui::widgets::table::{self, Column, Width};
use podbag_ui::{Id, Rect, VirtualList};

use crate::app::{Desktop, Tab};
use crate::fmt;
use crate::icons::Icon;
use crate::tr::Tr;
use crate::views::blocks;

pub const FILES: Id = Id(0x6669_6c65_7301);
pub const REFRESH: Id = Id(0x6669_6c65_7302);

pub struct State {
    pending: Option<Arc<()>>,
    result: Option<Result<ImageFiles, String>>,
    selected: usize,
    list: VirtualList,
    details: ScrollState,
}

impl Default for State {
    fn default() -> Self {
        Self {
            pending: None,
            result: None,
            selected: 0,
            list: VirtualList::new(34., 40.),
            details: ScrollState::default(),
        }
    }
}

pub fn load(d: &mut Desktop) {
    let Some(detail) = d
        .detail
        .as_mut()
        .filter(|x| x.kind == Kind::Images && x.tab == Tab::Files)
    else {
        return;
    };
    if detail.files.pending.is_some() {
        return;
    }
    let session = d.session;
    let id = detail.id.clone();
    let request = Arc::new(());
    detail.files.pending = Some(request.clone());
    blocks::spawn(
        d,
        move |api| api.image_files(session, &id),
        move |d, result| {
            if d.session != session {
                return;
            }
            let Some(detail) = &mut d.detail else { return };
            let state = &mut detail.files;
            if state
                .pending
                .as_ref()
                .is_some_and(|pending| Arc::ptr_eq(pending, &request))
            {
                state.pending = None;
                state.result = Some(result);
            }
        },
    );
}

pub fn paint(d: &mut Desktop, ui: &mut Ui, mut panel: Rect) {
    let tr = d.tr;
    let supports_layers = d.supports_image_layers();
    let mut open_layer = None;
    let state = &mut d.detail.as_mut().unwrap().files;
    let t = ui.theme;
    let refresh = button::icon_button(
        ui,
        REFRESH,
        Rect::new(panel.right() - 32., panel.y, 32., 32.),
        Icon::Refresh.id(),
        &tr.t("action.refresh"),
        IconKind::Plain,
        state.pending.is_none(),
    );
    let summary_w = (panel.w - 42.).max(1.);
    let text = match &state.result {
        Some(Ok(report)) => tr.tv(
            "files.summary",
            &[
                ("n", &fmt::number(report.files.len() as f64, 0, tr.lang)),
                ("total", &fmt::size(report.total_bytes, tr.lang)),
                ("shared", &fmt::size(report.shared_bytes, tr.lang)),
            ],
        ),
        Some(Err(e)) => tr.tv("files.error", &[("error", e)]),
        None => tr.t("files.loading"),
    };
    let h = ui.paragraph(
        panel.x,
        panel.y + 5.,
        summary_w,
        &text,
        ui.style(),
        if matches!(state.result, Some(Err(_))) {
            t.red
        } else {
            t.ink
        },
    );
    panel.cut_top((h + 10.).max(32.) + 10.);
    if let Some(Ok(report)) = &state.result {
        if report.files.is_empty() {
            ui.paragraph(
                panel.x,
                panel.y,
                panel.w,
                &tr.t("files.empty"),
                ui.style(),
                t.ink2,
            );
        } else {
            let side = if panel.w >= 600. {
                let side = panel.cut_right((panel.w * 0.37).min(480.));
                panel.cut_right(16.);
                side
            } else {
                let side = panel.cut_bottom(panel.h * 0.42);
                panel.cut_bottom(8.);
                side
            };
            let path = tr.t("detail.path");
            let size = tr.t("col.size");
            let cols = [
                Column {
                    label: &path,
                    width: Width::Flex(1.),
                },
                Column {
                    label: &size,
                    width: Width::Px(100.),
                },
            ];
            let selected = state.selected.min(report.files.len() - 1);
            let clicked = table::table(
                ui,
                FILES,
                panel,
                &cols,
                report.files.len(),
                &mut state.list,
                |ui, i, col, cell| {
                    let file = &report.files[i];
                    let ink = if i == selected { t.accent_text } else { t.ink };
                    if col == 0 {
                        let row = Rect::new(panel.x, cell.y, panel.w, cell.h - 1.);
                        if i == selected {
                            ui.p.rounded(row, 7., t.accent_soft);
                        }
                        let row_id = FILES.with(("row", i));
                        ui.focusable(row_id, FocusKind::Activate, row, 4.);
                        ui.label(cell, &file.path, ui.style().mono(), ink);
                        ui.tooltip(FILES.with(("path", i)), cell, &file.path);
                    } else {
                        ui.label(cell, &fmt::size(file.size, tr.lang), ui.style(), ink);
                    }
                },
            );
            if let Some(i) = clicked {
                state.selected = i;
                state.details.to_top();
                ui.repaint();
            }
            let index = clicked.unwrap_or(selected);
            scroll_view(
                ui,
                FILES.with("details"),
                side,
                &mut state.details,
                |ui, r| {
                    let (h, clicked) = file_details(ui, tr, r, report, index, supports_layers);
                    if clicked {
                        open_layer = Some(report.files[index].layer);
                    }
                    h
                },
            );
        }
    }
    if let Some(index) = open_layer {
        super::image_layers::open(d, index);
    } else if refresh {
        load(d);
    }
}

fn file_details(
    ui: &mut Ui,
    tr: Tr,
    r: Rect,
    report: &ImageFiles,
    index: usize,
    supports_layers: bool,
) -> (f32, bool) {
    let mut clicked = false;
    let file = &report.files[index];
    let t = ui.theme;
    let w = (r.w - 12.).max(1.);
    let mut y = r.y;
    y += blocks::small(ui, r.x, y, w, &tr.t("files.selected"), t.ink2) + 4.;
    y += ui.paragraph(r.x, y, w, &file.path, ui.style().mono().weight(600), t.ink) + 12.;
    if let Some(owners) = report.owner_groups.get(file.owners) {
        let heading = if owners.len() == 1 {
            tr.t("files.only")
        } else {
            tr.tv(
                "files.owners",
                &[("n", &fmt::number(owners.len() as f64, 0, tr.lang))],
            )
        };
        y += blocks::text(ui, r.x, y, w, &heading, t.ink) + 8.;
        for image in owners.iter().filter_map(|&i| report.images.get(i)) {
            let label = if image.names.is_empty() {
                image.digest.clone()
            } else {
                image.names.join(", ")
            };
            y += ui.paragraph(r.x, y, w, &label, ui.style().mono(), t.ink2) + 6.;
        }
    }
    if let Some(layer) = report.layers.get(file.layer) {
        y += 12.;
        let source = tr.tv(
            "files.sourceLayer",
            &[
                ("n", &(file.layer + 1).to_string()),
                ("total", &report.layers.len().to_string()),
            ],
        );
        if supports_layers {
            let width = button::width(ui, &source, None, false).min(w);
            clicked = button::button(
                ui,
                FILES.with("source-layer"),
                Rect::new(r.x, y, width, 30.),
                &source,
                None,
                button::Kind::Normal,
                true,
            );
            y += 36.;
        } else {
            y += blocks::text(ui, r.x, y, w, &source, t.ink) + 6.;
        }
        y += blocks::small(ui, r.x, y, w, "Diff ID", t.ink2) + 2.;
        y += blocks::pre(ui, FILES.with("layer-id"), r.x, y, w, &layer.diff_id) + 8.;
        if !layer.created_by.is_empty() {
            y += blocks::small(ui, r.x, y, w, &tr.t("files.buildCommand"), t.ink2) + 2.;
            y += blocks::pre(ui, FILES.with("created-by"), r.x, y, w, &layer.created_by);
        }
    }
    (y - r.y, clicked)
}
