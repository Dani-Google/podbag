//! Run Terraform from a project directory using the local Podbag engine.
use super::blocks::{self, Buttons};
use super::{TOOLBAR_H, title_bar};
use crate::app::Desktop;
use crate::icons::Icon;
use podbag_desktop_core::terraform::{Action, IMAGE, MirrorUsage};
use podbag_ui::ui::Ui;
use podbag_ui::widgets::button::Kind;
use podbag_ui::widgets::scroll::{ScrollState, scroll_view};
use podbag_ui::widgets::text_field::text_field;
use podbag_ui::{Id, Rect, TextInput};

pub struct State {
    pub path: TextInput,
    pub version: TextInput,
    pub pending: bool,
    last_usage: Option<(u64, MirrorUsage)>,
    output: String,
    scroll: ScrollState,
}

impl Default for State {
    fn default() -> Self {
        let mut version = blocks::input(Id::of("tf-version"), "");
        version.set_content("5.0.0");
        Self {
            path: blocks::input(Id::of("tf-path"), ""),
            version,
            pending: false,
            last_usage: None,
            output: String::new(),
            scroll: Default::default(),
        }
    }
}

pub fn paint(d: &mut Desktop, ui: &mut Ui, mut r: Rect) {
    title_bar(ui, r.cut_top(TOOLBAR_H), "Terraform");
    let mut scroll = std::mem::take(&mut d.terraform.scroll);
    scroll_view(ui, Id::of("tf-scroll"), r, &mut scroll, |ui, area| {
        let (x, w) = (area.x + 22., (area.w - 44.).max(80.));
        let mut y = area.y + 18.;
        let editable = !d.terraform.pending;
        y += blocks::small(ui, x, y, w, IMAGE, ui.theme.ink2) + 12.;
        y += blocks::text(ui, x, y, w, &d.t("tf.project"), ui.theme.ink) + 6.;
        text_field(
            ui,
            &mut d.terraform.path,
            Rect::new(x, y, w, 34.),
            None,
            editable,
        );
        y += 48.;
        y += blocks::text(ui, x, y, w, &d.t("tf.version"), ui.theme.ink) + 6.;
        text_field(
            ui,
            &mut d.terraform.version,
            Rect::new(x, y, w.min(210.), 34.),
            None,
            editable,
        );
        y += 43.;
        y += blocks::small(ui, x, y, w, &d.t("tf.help"), ui.theme.ink2) + 16.;
        let enabled =
            d.connection.local && editable && !d.terraform.path.content().trim().is_empty();
        let mut buttons = Buttons::new(x, y, w);
        for (action, icon) in [
            (Action::Init, Icon::Pull),
            (Action::Validate, Icon::Check),
            (Action::Plan, Icon::Inspect),
        ] {
            if buttons.add(
                ui,
                Id::of(("terraform", action.name())),
                action.name(),
                Some(icon),
                Kind::Normal,
                enabled,
            ) {
                start(d, action);
            }
        }
        y += buttons.height(y) + 14.;
        if let Some((session, usage)) = d.terraform.last_usage
            && session == d.session
            && d.connection.local
        {
            y += usage_card(d, ui, x, y, w, usage) + 12.;
        }
        if !d.connection.local {
            y += blocks::text(ui, x, y, w, &d.t("tf.local"), ui.theme.ink2) + 8.;
        }
        if !d.terraform.output.is_empty() {
            y += blocks::pre(ui, Id::of("tf-output"), x, y, w, &d.terraform.output);
        }
        y - area.y + 20.
    });
    d.terraform.scroll = scroll;
}

fn usage_card(d: &Desktop, ui: &mut Ui, x: f32, y: f32, w: f32, usage: MirrorUsage) -> f32 {
    let baseline = usage.project_file_bytes;
    let actual = usage.allocated_bytes;
    let delta = baseline.abs_diff(actual);
    let mib = |bytes: u64| format!("{:.2} MiB", bytes as f64 / 1_048_576.);
    let headline = if baseline == 0 {
        mib(delta)
    } else {
        let percent = 100. * delta as f64 / baseline as f64;
        if delta > 0 && percent < 0.1 {
            "<0.1%".into()
        } else {
            format!("{percent:.1}%")
        }
    };
    let (title, change, accent, icon) = if actual > baseline {
        ("tf.extra", "tf.overhead", ui.theme.amber, Icon::Plus)
    } else {
        ("tf.saved", "tf.savings", ui.theme.green, Icon::Compress)
    };
    blocks::card(ui, Id::of("tf-mirror-usage"), x, y, w, |ui, x, y, w| {
        let mut h = blocks::small(ui, x, y, w, &d.t("tf.usageScope"), ui.theme.ink2) + 4.;
        let text = d.tv(title, &[("amount", &headline)]);
        h += ui.paragraph(
            x,
            y + h,
            w,
            &text,
            ui.style().with_size(32.).weight(700),
            accent,
        ) + 4.;
        if baseline > 0 {
            ui.p.icon(icon.id(), Rect::new(x, y + h + 2., 16., 16.), accent);
            let detail = format!("{}  {}", d.t(change), mib(delta));
            h += blocks::text(ui, x + 22., y + h, w - 22., &detail, ui.theme.ink2);
        }
        let scale = baseline.max(actual);
        for (icon, key, bytes, color) in [
            (Icon::Copy, "tf.logical", baseline, ui.theme.muted),
            (Icon::Volumes, "tf.allocated", actual, accent),
        ] {
            h += 15.;
            let label = d.t(key);
            let value = ui.text(&mib(bytes), ui.style().with_size(17.).weight(700));
            let label_width = w - 22. - value.width - 12.;
            let stacked = label_width < 90.;
            ui.p.icon(icon.id(), Rect::new(x, y + h + 2., 16., 16.), color);
            let label_h = blocks::text(
                ui,
                x + 22.,
                y + h,
                if stacked { w - 22. } else { label_width },
                &label,
                ui.theme.ink2,
            )
            .max(20.);
            let value_y = if stacked { h + label_h } else { h };
            ui.p.draw_text(
                &value,
                x + (w - value.width).max(0.),
                y + value_y,
                ui.theme.ink,
            );
            h = (h + label_h).max(value_y + value.height) + 5.;

            let track = Rect::new(x, y + h, w, 10.);
            ui.p.rounded(track, 5., ui.theme.gray_soft);
            if bytes > 0 {
                let width = w * (bytes as f64 / scale as f64) as f32;
                ui.p.rounded(Rect { w: width, ..track }, 5_f32.min(width / 2.), color);
            }
            h += track.h;
        }
        h
    })
}

fn start(d: &mut Desktop, action: Action) {
    if d.terraform.pending || !d.connection.local {
        return;
    }
    let path = d.terraform.path.content().trim().to_owned();
    let version = d.terraform.version.content().trim().to_owned();
    let session = d.session;
    if action == Action::Init {
        d.terraform.last_usage = None;
    }
    let header = format!("terraform {}  ·  {}", action.name(), path);
    d.terraform.output = format!("{header} …");
    d.terraform.pending = true;
    blocks::spawn(
        d,
        move |api| api.terraform(session, &path, &version, action),
        move |d, result| {
            d.terraform.pending = false;
            d.terraform.output = if d.session != session {
                String::new()
            } else {
                match result {
                    Ok(reply) => {
                        if let Some(usage) = reply.usage {
                            d.terraform.last_usage = Some((session, usage));
                        }
                        format!("{header}\n{}", reply.log)
                    }
                    Err(error) => format!("{header}\n{error}"),
                }
            };
        },
    );
}
