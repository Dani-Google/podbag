//! Manage the local engine's Git workspaces.

use super::dashboard::Change;
use super::dialog::{Error, Result, Screen};
use podbag::sandbox::{self, Action, Branches, DEFAULT_IMAGE, GitCreate, Status, Summary};
use std::path::{Path, PathBuf};

pub fn open(ui: &mut Screen, exe: &Path) -> Result<Change> {
    let title = ui.t("nav.sandboxes");
    let mut draft = GitCreate {
        assigned_agent: None,
        assigned_model: None,
        name: String::new(),
        image: DEFAULT_IMAGE.into(),
        repo: std::env::current_dir()?,
        reference: "HEAD".into(),
    };
    loop {
        let entries = ui.work(&ui.t("sandbox.loading"), |_| sandbox::list(exe))?;
        let mut rows = vec![
            format!("+ {}", ui.t("sandbox.create")),
            ui.t("action.refresh"),
        ];
        rows.extend(entries.iter().map(|s| summary(ui, s)));
        let result = match ui.pick(&title, &rows)? {
            0 => create(ui, exe, &mut draft, &entries).map(|()| Change::None),
            1 => continue,
            i => actions(ui, exe, &entries[i - 2]),
        };
        match result {
            Ok(Change::None) | Err(Error::Back) => {}
            Ok(change) => return Ok(change),
            Err(Error::Failed(message)) => ui.message(&title, &message)?,
            Err(e) => return Err(e),
        }
    }
}

fn summary(ui: &Screen, s: &Summary) -> String {
    let source = s.git.as_ref().map_or_else(
        || ui.t("sandbox.directory"),
        |source| format!("{} · {}", source.display_ref(), source.short_commit()),
    );
    let mut text = format!(
        "{} · {} · {source}",
        s.name,
        ui.t(&format!("sandbox.{}", s.status.name()))
    );
    if let Some(agent) = &s.assigned_agent {
        text.push_str(&format!(" · {} {agent}", ui.t("sandbox.assignedAgent")));
    }
    if !s.detected_agents.is_empty() {
        text.push_str(&format!(
            " · {} {}",
            ui.t("sandbox.detectedAgents"),
            s.detected_agents.join(", ")
        ));
    }
    if let Some(model) = &s.assigned_model {
        text.push_str(&format!(" · {} {model}", ui.t("sandbox.assignedModel")));
    }
    if !s.detected_models.is_empty() {
        text.push_str(&format!(
            " · {} {}",
            ui.t("sandbox.detectedModels"),
            s.detected_models.join(", ")
        ));
    }
    text
}

fn create(ui: &mut Screen, exe: &Path, draft: &mut GitCreate, entries: &[Summary]) -> Result<()> {
    let title = ui.t("sandbox.chooseBranch");
    draft.reference = loop {
        let branches = match ui.work(&ui.t("sandbox.readingBranches"), |_| {
            sandbox::branches(exe, &draft.repo)
        }) {
            Ok(branches) => branches,
            Err(Error::Failed(message)) => {
                ui.message(&ui.t("sandbox.repoLabel"), &message)?;
                change_repo(ui, draft)?;
                continue;
            }
            Err(error) => return Err(error),
        };
        let choices: Vec<_> = branches.choices().collect();
        let mut rows: Vec<_> = choices.iter().map(|&branch| branch.to_owned()).collect();
        rows.extend([
            ui.t("sandbox.customRef"),
            ui.t("sandbox.changeRepo"),
            format!("{} · {}", ui.t("sandbox.options"), draft.image),
        ]);
        let header = format!(
            "{title} · {}",
            draft
                .repo
                .file_name()
                .unwrap_or(draft.repo.as_os_str())
                .to_string_lossy()
        );
        let selected = ui.pick(&header, &rows)?;
        if let Some(branch) = choices.get(selected) {
            break Branches::git_ref(branch);
        }
        match selected - choices.len() {
            0 => break ui.field("sandbox.ref", &draft.reference)?,
            1 => change_repo(ui, draft)?,
            _ => match options(ui, draft) {
                Ok(()) | Err(Error::Back) => (),
                Err(error) => return Err(error),
            },
        }
    };
    let mut spec = draft.clone();
    if spec.name.trim().is_empty() {
        spec.name = sandbox::suggested_name(spec.revision(), entries);
    }
    ui.work(&ui.t("sandbox.creating"), |_| sandbox::create(exe, &spec))?;
    draft.name.clear();
    draft.assigned_agent = None;
    draft.assigned_model = None;
    Ok(())
}

fn change_repo(ui: &mut Screen, draft: &mut GitCreate) -> Result<()> {
    draft.repo = PathBuf::from(
        ui.field("sandbox.repo", &draft.repo.to_string_lossy())?
            .trim(),
    );
    Ok(())
}

fn options(ui: &mut Screen, draft: &mut GitCreate) -> Result<()> {
    let name = if draft.name.is_empty() {
        ui.t("sandbox.autoName")
    } else {
        draft.name.clone()
    };
    let rows = [
        format!("{} · {name}", ui.t("col.name")),
        format!("{} · {}", ui.t("col.image"), draft.image),
        format!(
            "{} · {}",
            ui.t("sandbox.assignedAgent"),
            draft.assigned_agent.as_deref().unwrap_or("—")
        ),
        format!(
            "{} · {}",
            ui.t("sandbox.assignedModel"),
            draft.assigned_model.as_deref().unwrap_or("—")
        ),
    ];
    match ui.pick(&ui.t("sandbox.options"), &rows)? {
        0 => draft.name = ui.field("col.name", &draft.name)?,
        1 => draft.image = ui.field("col.image", &draft.image)?,
        2 => {
            let agent = ui.field(
                "sandbox.assignedAgent",
                draft.assigned_agent.as_deref().unwrap_or(""),
            )?;
            draft.assigned_agent = (!agent.trim().is_empty()).then(|| agent.trim().to_owned());
        }
        _ => {
            let model = ui.field(
                "sandbox.assignedModel",
                draft.assigned_model.as_deref().unwrap_or(""),
            )?;
            draft.assigned_model = (!model.trim().is_empty()).then(|| model.trim().to_owned());
        }
    }
    Ok(())
}

fn actions(ui: &mut Screen, exe: &Path, s: &Summary) -> Result<Change> {
    let mut keys = vec![if s.status.active() {
        "action.stop"
    } else {
        "action.start"
    }];
    if s.status == Status::Running {
        keys.push("action.shell");
    }
    if s.git.is_some() {
        keys.push("sandbox.savePatch");
    }
    if !s.status.active() {
        keys.push("action.remove");
    }
    keys.push("sandbox.mcp");
    let title = summary(ui, s);
    let key = keys[ui.pick(&title, &keys.iter().map(|k| ui.t(k)).collect::<Vec<_>>())?];
    let operation = match key {
        "action.start" => Action::Start,
        "action.stop" => Action::Stop,
        "action.shell" => {
            return Ok(Change::SandboxShell {
                id: s.id.clone(),
                name: s.name.clone(),
            });
        }
        "sandbox.savePatch" => {
            let default = std::env::current_dir()?.join(format!("{}.patch", s.name));
            let path = ui.field("sandbox.patchPath", &default.to_string_lossy())?;
            Action::SavePatch(PathBuf::from(path.trim()))
        }
        "sandbox.mcp" => {
            ui.message(
                &ui.t("sandbox.mcp"),
                &format!("podbag sandbox mcp --sandbox {}", s.id),
            )?;
            return Ok(Change::None);
        }
        "action.remove" => {
            let confirmation = ui.t("sandbox.removeConfirm").replace("{name}", &s.name);
            ui.confirm(&confirmation, "action.remove")?;
            Action::Remove
        }
        _ => unreachable!("sandbox action"),
    };
    ui.work(&ui.t(key), |_| sandbox::act(exe, &s.id, &operation))?;
    if let Action::SavePatch(path) = operation {
        ui.message(&ui.t("sandbox.patchSaved"), &path.display().to_string())?;
    }
    Ok(Change::None)
}
