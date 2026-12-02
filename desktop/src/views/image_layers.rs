//! Layer changes in base-to-top order, relative to each layer's parent filesystem.

use std::sync::Arc;

use podbag_desktop_core::{FileChange, LayerChanges};
use podbag_ui::focus::FocusKind;
use podbag_ui::ui::Ui;
use podbag_ui::widgets::button::{self, Kind as ButtonKind};
use podbag_ui::widgets::table::{self, Column, Width};
use podbag_ui::{Id, Rect, VirtualList};

use crate::app::{Desktop, Tab};
use crate::tr::Tr;
use crate::views::blocks;

pub const LAYERS: Id = Id(0x6c61_7965_7273);
const CHANGES: Id = Id(0x6469_6666_7301);

pub struct State {
    pending: Option<Arc<()>>,
    result: Option<Result<Vec<LayerChanges>, String>>,
    selected: usize,
    reveal: bool,
    layers: VirtualList,
    files: VirtualList,
}

impl Default for State {
    fn default() -> Self {
        Self {
            pending: None,
            result: None,
            selected: 0,
            reveal: false,
            layers: VirtualList::new(34., 40.),
            files: VirtualList::new(34., 40.),
        }
    }
}

pub fn open(d: &mut Desktop, index: usize) {
    if let Some(detail) = &mut d.detail {
        detail.layers.selected = index;
        detail.layers.reveal = true;
        detail.layers.files.set_offset(0.);
        d.set_tab(Tab::Layers);
    }
}

pub fn load(d: &mut Desktop) {
    let Some(detail) = &mut d.detail else { return };
    if detail.layers.pending.is_some() || matches!(detail.layers.result, Some(Ok(_))) {
        return;
    }
    let id = detail.id.clone();
    let session = d.session;
    let request = Arc::new(());
    detail.layers.pending = Some(request.clone());
    detail.layers.result = None;
    blocks::spawn(
        d,
        move |api| api.image_layer_changes(session, &id),
        move |d, result| {
            if let Some(detail) = &mut d.detail
                && d.session == session
                && detail
                    .layers
                    .pending
                    .as_ref()
                    .is_some_and(|r| Arc::ptr_eq(r, &request))
            {
                detail.layers.pending = None;
                detail.layers.result = Some(result);
            }
        },
    );
}

pub fn paint(d: &mut Desktop, ui: &mut Ui, mut panel: Rect) {
    let tr = d.tr;
    let t = ui.theme;
    let state = &mut d.detail.as_mut().unwrap().layers;
    let report = match &state.result {
        Some(Ok(report)) if !report.is_empty() => report,
        Some(Err(e)) => {
            let error = tr.tv("layers.error", &[("error", e)]);
            let h = ui.paragraph(panel.x, panel.y, panel.w, &error, ui.style(), t.red);
            panel.cut_top(h + 8.);
            let label = tr.t("action.retry");
            let w = button::width(ui, &label, None, false);
            if button::button(
                ui,
                LAYERS.with("retry"),
                panel.cut_top(30.).with_w(w),
                &label,
                None,
                ButtonKind::Normal,
                true,
            ) {
                load(d);
            }
            return;
        }
        other => {
            let key = if other.is_none() {
                "layers.loading"
            } else {
                "layers.none"
            };
            ui.paragraph(panel.x, panel.y, panel.w, &tr.t(key), ui.style(), t.ink2);
            return;
        }
    };
    let left = if panel.w >= 600. {
        let r = panel.cut_left((panel.w * 0.40).min(460.));
        panel.cut_left(20.);
        r
    } else {
        let r = panel.cut_top(panel.h * 0.35);
        panel.cut_top(12.);
        r
    };
    let cols = [
        Column {
            label: &tr.t("layers.layer"),
            width: Width::Px(70.),
        },
        Column {
            label: &tr.t("files.buildCommand"),
            width: Width::Flex(1.),
        },
    ];
    let body = table::header(ui, LAYERS, left, &cols, &mut state.layers);
    state.layers.layout(body, report.len());
    state.selected = state.selected.min(report.len() - 1);
    if std::mem::take(&mut state.reveal) {
        state.layers.scroll_into_view(state.selected);
    }
    let clicked = table::rows(
        ui,
        LAYERS,
        body,
        &cols,
        &mut state.layers,
        |ui, i, col, cell| {
            let layer = &report[i].layer;
            let active = i == state.selected;
            let ink = if active { t.accent_text } else { t.ink };
            if col == 0 {
                let row = Rect::new(left.x, cell.y, left.w, cell.h - 1.);
                if active {
                    ui.p.rounded(row, 7., t.accent_soft);
                }
                ui.focusable(LAYERS.with(("row", i)), FocusKind::Activate, row, 4.);
                ui.label(cell, &(i + 1).to_string(), ui.style().weight(600), ink);
            } else {
                let label = if layer.created_by.is_empty() {
                    "—"
                } else {
                    &layer.created_by
                };
                ui.label(cell, label, ui.style().mono(), ink);
                ui.tooltip(LAYERS.with(("command", i)), cell, label);
            }
        },
    );
    if let Some(i) = clicked {
        state.selected = i;
        state.files.set_offset(0.);
        ui.repaint();
    }
    let selected = &report[state.selected];
    let heading = tr.tv(
        "layers.selected",
        &[
            ("n", &(state.selected + 1).to_string()),
            ("total", &report.len().to_string()),
        ],
    );
    ui.label(
        panel.cut_top(28.),
        &heading,
        ui.style().with_size(18.).weight(700),
        t.ink,
    );
    let id_rect = panel.cut_top(24.);
    ui.label(id_rect, &selected.layer.diff_id, ui.style().mono(), t.ink2);
    ui.tooltip(LAYERS.with("diff-id"), id_rect, &selected.layer.diff_id);
    panel.cut_top(8.);
    changes(ui, tr, panel, selected, &mut state.files);
}

fn changes(ui: &mut Ui, tr: Tr, panel: Rect, layer: &LayerChanges, list: &mut VirtualList) {
    let t = ui.theme;
    if layer.files.is_empty() {
        ui.paragraph(
            panel.x,
            panel.y,
            panel.w,
            &tr.t("layers.empty"),
            ui.style(),
            t.ink2,
        );
        return;
    }
    let cols = [
        Column {
            label: &tr.t("detail.path"),
            width: Width::Flex(1.),
        },
        Column {
            label: &tr.t("layers.change"),
            width: Width::Px(110.),
        },
    ];
    table::table(
        ui,
        CHANGES,
        panel,
        &cols,
        layer.files.len(),
        list,
        |ui, i, col, cell| {
            let file = &layer.files[i];
            if col == 0 {
                ui.label(cell, &file.path, ui.style().mono(), t.ink);
                ui.tooltip(CHANGES.with(("path", i)), cell, &file.path);
            } else {
                let (key, ink) = match file.change {
                    FileChange::Added => ("layers.added", t.green),
                    FileChange::Modified => ("layers.modified", t.amber),
                };
                ui.label(cell, &tr.t(key), ui.style().weight(600), ink);
            }
        },
    );
}
