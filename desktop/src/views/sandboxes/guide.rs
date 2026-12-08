//! First-visit guide on the Git sandboxes page.
use super::blocks::{self, Buttons};
use crate::app::Desktop;
use crate::icons::Icon;
use podbag_ui::widgets::button::{self, IconKind, Kind};
use podbag_ui::widgets::scroll::scroll_view;
use podbag_ui::{Color, Id, Rect, ui::Ui};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Sharing,
    Workspace,
    Mcp,
}

impl Step {
    fn index(self) -> usize {
        match self {
            Self::Sharing => 0,
            Self::Workspace => 1,
            Self::Mcp => 2,
        }
    }

    fn copy(self) -> (&'static str, &'static str) {
        match self {
            Self::Sharing => ("sandbox.guideShareTitle", "sandbox.guideShareBody"),
            Self::Workspace => ("sandbox.guideWorkTitle", "sandbox.guideWorkBody"),
            Self::Mcp => ("sandbox.guideMcpTitle", "sandbox.guideMcpBody"),
        }
    }
}

pub(super) fn open_button(d: &Desktop, ui: &mut Ui, bar: Rect, title_end: f32, right: f32) -> bool {
    let id = Id::of("sandbox-guide-open");
    let label = d.t("sandbox.guide");
    let icon = Icon::Tutorials.id();
    let width = button::width(ui, &label, Some(icon), false);
    let y = bar.y + (bar.h - 34.) / 2.;
    if right - width < title_end + 8. {
        return button::icon_button(
            ui,
            id,
            Rect::new(right - 32., y, 32., 34.),
            icon,
            &label,
            IconKind::Plain,
            true,
        );
    }
    button::button(
        ui,
        id,
        Rect::new(right - width, y, width, 34.),
        &label,
        Some(icon),
        Kind::Normal,
        true,
    )
}

fn dismiss(d: &mut Desktop, ui: &mut Ui) {
    d.sandboxes.guide_step = None;
    if !d.settings.sandbox_guide_seen {
        d.settings.sandbox_guide_seen = true;
        d.save_settings();
    }
    ui.focus(None);
    ui.repaint();
}

pub(super) fn paint(d: &mut Desktop, ui: &mut Ui, mut bounds: Rect, step: Step) {
    let footer = (bounds.h < 480.).then(|| bounds.cut_bottom(54.));
    let mut scroll = std::mem::take(&mut d.sandboxes.guide_scroll);
    scroll_view(
        ui,
        Id::of("sandbox-guide-scroll"),
        bounds,
        &mut scroll,
        |ui, area| {
            let w = (area.w - 32.).min(760.);
            let x = area.x + (area.w - w) / 2.;
            let top = if area.w > 720. { 36. } else { 16. };
            top + blocks::card(
                ui,
                Id::of("sandbox-guide-card"),
                x,
                area.y + top,
                w,
                |ui, x, y, w| {
                    let used = body(d, ui, x, y, w, step, footer.is_some());
                    if footer.is_none() {
                        used + 20. + navigation(d, ui, x, y + used + 20., w, step)
                    } else {
                        used
                    }
                },
            ) + 20.
        },
    );
    if let Some(footer) = footer {
        ui.p.fill(footer, ui.theme.surface);
        ui.p.fill(Rect::new(footer.x, footer.y, footer.w, 1.), ui.theme.line);
        navigation(d, ui, footer.x + 20., footer.y + 11., footer.w - 40., step);
    }
    if d.sandboxes.guide_step != Some(step) {
        scroll.to_top();
    }
    d.sandboxes.guide_scroll = scroll;
}

fn body(d: &mut Desktop, ui: &mut Ui, x: f32, y: f32, w: f32, step: Step, compact: bool) -> f32 {
    let t = ui.theme;
    let skip = d.t("star.skip");
    let skip_w = button::width(ui, &skip, None, false);
    let heading = format!("{}   {} / 3", d.t("sandbox.guide"), step.index() + 1);
    ui.p.icon(
        Icon::Tutorials.id(),
        Rect::new(x, y + 8., 17., 17.),
        t.accent_text,
    );
    ui.label(
        Rect::new(x + 24., y, w - skip_w - 32., 32.),
        &heading,
        ui.style().with_size(13.).weight(600),
        t.ink2,
    );
    if button::button(
        ui,
        Id::of("sandbox-guide-skip"),
        Rect::new(x + w - skip_w, y, skip_w, 32.),
        &skip,
        None,
        Kind::Normal,
        true,
    ) {
        dismiss(d, ui);
        return 32.;
    }
    let segment = (w - 8.) / 3.;
    for i in 0..3 {
        ui.p.rounded(
            Rect::new(x + i as f32 * (segment + 4.), y + 46., segment, 3.),
            1.5,
            if i <= step.index() { t.accent } else { t.line },
        );
    }
    let (title, explanation) = step.copy();
    let mut cy = y + if compact { 56. } else { 70. };
    cy += blocks::heading(ui, x, cy, w, &d.t(title), 23.) + 16.;
    let illustration = Rect::new(x, cy, w, if compact { 104. } else { 138. });
    diagram(d, ui, illustration, step);
    cy += illustration.h + 16.;
    cy - y + blocks::text(ui, x, cy, w, &d.t(explanation), t.ink)
}

fn navigation(d: &mut Desktop, ui: &mut Ui, x: f32, y: f32, w: f32, step: Step) -> f32 {
    let mut buttons = Buttons::new(x, y, w);
    if step != Step::Sharing
        && buttons.add(
            ui,
            Id::of("sandbox-guide-back"),
            &d.t("action.back"),
            Some(Icon::Back),
            Kind::Normal,
            true,
        )
    {
        d.sandboxes.guide_step = Some(if step == Step::Mcp {
            Step::Workspace
        } else {
            Step::Sharing
        });
        ui.focus(Some(Id::of("sandbox-guide-next")));
        ui.repaint();
    }
    let create = step == Step::Mcp && d.connection.local && d.reachable();
    let (key, glyph) = match step {
        Step::Mcp if create => ("sandbox.new", Icon::Plus),
        Step::Mcp => ("training.done", Icon::Check),
        _ => ("sandbox.guideNext", Icon::Forward),
    };
    if buttons.add(
        ui,
        Id::of("sandbox-guide-next"),
        &d.t(key),
        Some(glyph),
        Kind::Primary,
        true,
    ) {
        match step {
            Step::Sharing | Step::Workspace => {
                d.sandboxes.guide_step = Some(if step == Step::Sharing {
                    Step::Workspace
                } else {
                    Step::Mcp
                });
                ui.repaint();
            }
            Step::Mcp => {
                dismiss(d, ui);
                if create {
                    d.sandboxes.show_create = true;
                    d.sandboxes.scroll.to_top();
                    ui.focus(Some(d.sandboxes.repo.id));
                }
            }
        }
    }
    buttons.height(y)
}

fn diagram(d: &Desktop, ui: &mut Ui, rect: Rect, step: Step) {
    let Rect { x, y, w, h } = rect;
    let t = ui.theme;
    ui.p.rounded_gradient(Rect::new(x, y, w, h), 9., t.accent_soft, t.sunken);
    let span = (w - 20.).min(560.);
    let left = x + (w - span) / 2.;
    let ys = y + h / 2.;
    match step {
        Step::Sharing => {
            let node_w = (span * 0.40).min(162.);
            let a = Rect::new(left, ys - 21., node_w, 42.);
            let b = Rect::new(left + span - node_w, ys - 49., node_w, 40.);
            let c = Rect::new(b.x, ys + 9., node_w, 40.);
            let fork = (a.right() + b.x) / 2.;
            ui.p.fill(
                Rect::new(a.right(), ys - 1., fork - a.right(), 2.),
                t.accent,
            );
            ui.p.fill(Rect::new(fork - 1., ys - 30., 2., 60.), t.accent);
            for row in [b, c] {
                ui.p.fill(Rect::new(fork, row.y + 19., row.x - fork, 2.), t.accent);
            }
            node(
                ui,
                a,
                Icon::Images,
                &d.t("sandbox.guideShared"),
                t.accent_text,
            );
            node(ui, b, Icon::Containers, "workspace-a", t.green);
            node(ui, c, Icon::Containers, "workspace-b", t.green);
        }
        Step::Workspace | Step::Mcp => {
            let (nodes, ink) = if step == Step::Workspace {
                (
                    [
                        (Icon::Images, "sample-app"),
                        (Icon::GitSandbox, "feature/ui"),
                        (Icon::Shell, "/workspace"),
                    ],
                    t.green,
                )
            } else {
                (
                    [
                        (Icon::Containers, "/workspace"),
                        (Icon::Mcp, "MCP"),
                        (Icon::Shell, "sandbox_list"),
                    ],
                    t.accent_text,
                )
            };
            let cell = span / 3.;
            ui.p.fill(Rect::new(left + cell / 2., ys - 13., 2. * cell, 2.), ink);
            for (i, (icon, label)) in nodes.into_iter().enumerate() {
                let center = left + (i as f32 + 0.5) * cell;
                let tile = Rect::new(center - 22., ys - 34., 44., 44.);
                ui.p.bordered(tile, 10., t.surface, 1., t.line);
                ui.p.icon(icon.id(), tile.center(24., 24.), ink);
                let style = ui
                    .style()
                    .mono()
                    .with_size(if cell < 100. { 10. } else { 12. });
                let width = ui.text(label, style).width.min(cell);
                ui.label(
                    Rect::new(center - width / 2., ys + 17., width + 1., 23.),
                    label,
                    style,
                    t.ink,
                );
            }
        }
    }
}

fn node(ui: &mut Ui, r: Rect, icon: Icon, label: &str, ink: Color) {
    let t = ui.theme;
    ui.p.bordered(r, 8., t.surface, 1., t.line);
    let size = if r.w < 100. { 13. } else { 18. };
    let style = ui
        .style()
        .with_size(if r.w < 104. { 10. } else { 13. })
        .weight(600);
    let text_w = ui.text(label, style).width.min((r.w - size - 10.).max(1.));
    let group = r.center(text_w + size + 5., r.h);
    ui.p.icon(
        icon.id(),
        Rect::new(group.x, r.y + (r.h - size) / 2., size, size),
        ink,
    );
    ui.label(
        Rect::new(group.x + size + 5., r.y, text_w + 1., r.h),
        label,
        style,
        t.ink,
    );
}
