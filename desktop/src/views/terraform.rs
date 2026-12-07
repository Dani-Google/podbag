//! Run Terraform from a project directory using the local Podbag engine.
use super::blocks::{self, Buttons};
use super::{TOOLBAR_H, title_bar};
use crate::app::Desktop;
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
        for action in [Action::Init, Action::Validate, Action::Plan] {
            if buttons.add(
                ui,
                Id::of(("terraform", action.name())),
                action.name(),
                None,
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
            y += blocks::card(ui, Id::of("tf-mirror-usage"), x, y, w, |ui, x, y, w| {
                let mut h = blocks::small(ui, x, y, w, &d.t("tf.usageScope"), ui.theme.ink2) + 6.;
                let baseline = usage.project_file_bytes;
                let actual = usage.allocated_bytes;
                let key = if actual > baseline {
                    "tf.extra"
                } else {
                    "tf.saved"
                };
                let mib = |bytes: u64| format!("{:.2} MiB", bytes as f64 / 1_048_576.);
                let delta = baseline.abs_diff(actual);
                let mut amount = mib(delta);
                if baseline > 0 {
                    let percent = 100. * delta as f64 / baseline as f64;
                    if delta > 0 && percent < 0.1 {
                        amount.push_str(" (<0.1%)");
                    } else {
                        amount.push_str(&format!(" ({percent:.1}%)"));
                    }
                }
                let summary = d.tv(key, &[("amount", &amount)]);
                h += blocks::heading(ui, x, y + h, w, &summary, 23.) + 6.;
                let detail = d.tv(
                    "tf.usageDetail",
                    &[("logical", &mib(baseline)), ("actual", &mib(actual))],
                );
                h + blocks::text(ui, x, y + h, w, &detail, ui.theme.ink2)
            }) + 12.;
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
