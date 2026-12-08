//! Open an installed coding client with a session-scoped MCP server.
use super::{Desktop, Icon, Id, Rect, Summary, TextInput, Ui, blocks, button, dialog};
use crate::dialogs::{CANCEL, Dialog};
use podbag_desktop_core::sandbox_agent::{Client, Target};
use podbag_ui::widgets::button::{IconKind, Kind};
use podbag_ui::widgets::dialog::buttons_row;
use podbag_ui::widgets::radio::segmented;
use podbag_ui::widgets::text_field::text_field;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const CLIENT: Id = Id(0x6167_656e_7401);

pub struct AgentSetup {
    instance: Arc<()>,
    working: bool,
    error: Option<String>,
    workspace: Option<(Target, String)>,
    repository: TextInput,
    repo_scope: bool,
    client: Client,
}

impl AgentSetup {
    pub(super) fn open(d: &mut Desktop, entry: Option<&Summary>) {
        let repo = entry
            .and_then(|s| s.git.as_ref())
            .map(|g| g.repo.as_str())
            .unwrap_or("");
        let mut repository = blocks::input(Id::of("agent-repo-path"), &d.t("sandbox.repo"));
        repository.set_content(repo);
        let workspace = entry.map(|s| {
            let label = s.git.as_ref().map_or_else(
                || s.name.clone(),
                |g| format!("{}  ·  {}", s.name, g.display_ref()),
            );
            (
                Target::Workspace {
                    name: s.name.clone(),
                    id: s.id.clone(),
                },
                label,
            )
        });
        let client = match entry
            .and_then(|s| s.assigned_agent.as_deref())
            .map(Icon::for_agent)
        {
            Some(Icon::ClaudeCode) => Client::Claude,
            _ => Client::Codex,
        };
        d.open_dialog(Dialog::SandboxAgent(Box::new(Self {
            instance: Arc::new(()),
            working: false,
            error: None,
            workspace,
            repository,
            repo_scope: entry.is_none(),
            client,
        })));
    }

    fn current<'a>(d: &'a mut Desktop, instance: &Arc<()>) -> Option<&'a mut Self> {
        match d.dialog.as_mut() {
            Some(Dialog::SandboxAgent(form)) if Arc::ptr_eq(&form.instance, instance) => Some(form),
            _ => None,
        }
    }

    fn browse(&mut self, d: &Desktop) {
        let instance = self.instance.clone();
        let start = PathBuf::from(self.repository.content());
        let title = d.t("sandbox.repoLabel");
        blocks::spawn(
            d,
            move |_| {
                let mut picker = rfd::FileDialog::new().set_title(title);
                if start.is_dir() {
                    picker = picker.set_directory(start);
                }
                picker.pick_folder()
            },
            move |d, path| {
                if let (Some(form), Some(path)) = (Self::current(d, &instance), path) {
                    form.repository.set_content(&path.to_string_lossy());
                    form.error = None;
                }
            },
        );
    }

    fn launch(&mut self, d: &Desktop, target: Target) {
        let session = d.session;
        let client = self.client;
        let instance = self.instance.clone();
        self.working = true;
        self.error = None;
        blocks::spawn(
            d,
            move |api| api.open_sandbox_agent(session, client, &target),
            move |d, result| {
                let fallback = d.t("sandbox.agentLaunchFailed");
                if d.session != session {
                    return;
                }
                if let Some(form) = Self::current(d, &instance) {
                    form.working = false;
                    match result {
                        Ok(true) => d.dialog = None,
                        Ok(false) => form.error = Some(fallback),
                        Err(error) => form.error = Some(error),
                    }
                }
            },
        );
    }

    fn target(&self) -> Option<Target> {
        if !self.repo_scope {
            return self.workspace.as_ref().map(|(target, _)| target.clone());
        }
        let path = self.repository.content();
        // The Windows CLI also accepts the WSL path saved in a Git snapshot.
        (Path::new(path).is_absolute() || (cfg!(windows) && path.starts_with('/')))
            .then(|| Target::Repository(path.to_owned()))
    }
}

pub fn paint(d: &mut Desktop, ui: &mut Ui, form: &mut AgentSetup) -> bool {
    let mut close = false;
    let escape = dialog(ui, Id::of("agent-dialog"), 490., |ui, r| {
        let t = ui.theme;
        let close_r = Rect::new(r.right() - 30., r.y - 2., 30., 30.);
        close = button::icon_button(
            ui,
            CANCEL,
            close_r,
            Icon::Close.id(),
            &d.t("action.back"),
            IconKind::Plain,
            true,
        );
        let mut y =
            r.y + blocks::heading(ui, r.x, r.y, r.w - 40., &d.t("sandbox.openAgent"), 19.) + 7.;
        y += blocks::small(ui, r.x, y, r.w, &d.t("sandbox.agentSession"), t.ink2) + 18.;
        if form.working {
            return y - r.y + blocks::text(ui, r.x, y, r.w, &d.t("sandbox.checkAccess"), t.ink2);
        }
        if let Some(i) = segmented(
            ui,
            CLIENT,
            Rect::new(r.x, y, r.w, 36.),
            &[
                (Some(Icon::Codex.id()), "Codex"),
                (Some(Icon::ClaudeCode.id()), "Claude Code"),
            ],
            usize::from(form.client == Client::Claude),
        ) {
            form.error = None;
            form.client = if i == 0 {
                Client::Codex
            } else {
                Client::Claude
            };
        }
        y += 54.;
        y += blocks::heading(ui, r.x, y, r.w, &d.t("sandbox.mcpAccess"), 14.) + 8.;
        if form.workspace.is_some() {
            if let Some(i) = segmented(
                ui,
                Id::of("agent-scope"),
                Rect::new(r.x, y, r.w, 34.),
                &[
                    (Some(Icon::Containers.id()), &d.t("sandbox.oneWorkspace")),
                    (Some(Icon::GitSandbox.id()), &d.t("sandbox.repoLabel")),
                ],
                usize::from(form.repo_scope),
            ) {
                form.repo_scope = i == 1;
                form.error = None;
            }
            y += 44.;
        }
        let hint = if form.repo_scope {
            let browse = d.t("sandbox.browse");
            let width = button::width(ui, &browse, None, false);
            if text_field(
                ui,
                &mut form.repository,
                Rect::new(r.x, y, r.w - width - 8., 34.),
                Some(Icon::GitSandbox.id()),
                true,
            ) {
                form.error = None;
            }
            if button::button(
                ui,
                Id::of("agent-browse"),
                Rect::new(r.right() - width, y, width, 34.),
                &browse,
                None,
                Kind::Normal,
                true,
            ) {
                form.browse(d);
            }
            y += 40.;
            "sandbox.repoAccess"
        } else {
            if let Some((_, label)) = &form.workspace {
                y += blocks::heading(ui, r.x, y, r.w, label, 15.) + 5.;
            }
            "sandbox.workspaceAccess"
        };
        y += blocks::small(ui, r.x, y, r.w, &d.t(hint), t.ink2) + 17.;
        if let Some(error) = &form.error {
            y += blocks::small(ui, r.x, y, r.w, error, t.red) + 10.;
        }
        ui.p.fill(Rect::new(r.x, y, r.w, 1.), t.line);
        y += 15.;
        let client = match form.client {
            Client::Codex => "Codex",
            Client::Claude => "Claude Code",
        };
        let launch = d.tv("sandbox.launchClient", &[("client", client)]);
        let copy = d.t("sandbox.copyAgentConfig");
        let widths = [
            button::width(ui, &launch, Some(Icon::Shell.id()), false),
            button::width(ui, &copy, Some(Icon::Copy.id()), false),
        ];
        let buttons = buttons_row(r.x, y, r.w, &widths);
        let target = form.target();
        let copy_clicked = button::button(
            ui,
            Id::of("agent-copy"),
            buttons[1],
            &copy,
            Some(Icon::Copy.id()),
            Kind::Normal,
            target.is_some(),
        );
        let run_clicked = button::button(
            ui,
            Id::of("agent-launch"),
            buttons[0],
            &launch,
            Some(Icon::Shell.id()),
            Kind::Primary,
            target.is_some(),
        );
        if let Some(target) = target {
            if copy_clicked {
                let program = podbag_desktop_core::podbag_program();
                d.copy(&target.settings(form.client, &program), ui);
            }
            if run_clicked {
                form.launch(d, target);
            }
        }
        y + 32. - r.y
    });
    close || escape
}
