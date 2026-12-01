//! Desktop tools that operate on the host or the selected engine.
use super::dialog::{Error, Result, Screen};
use podbag::client::{Client, Target};
use podbag::dashboard::{
    builders, extensions, folders, local_kubernetes as kube, model_runner as model,
};
use std::path::{Path, PathBuf};

fn directory(name: &str) -> Result<PathBuf> {
    folders::data_dir()
        .map(|dir| dir.join(name))
        .ok_or_else(|| Error::Failed("The application data directory is unavailable.".into()))
}

pub fn cluster(ui: &mut Screen) -> Result<()> {
    if let Some(cluster) = kube::status()? {
        let action = ui.menu(
            "kube.localTitle",
            &["action.inspect", "kube.localReset", "action.remove"],
        )?;
        match action {
            0 => ui.json("kube.localTitle", &cluster),
            1 => {
                ui.confirm(
                    &format!("{} · {}", cluster.context, ui.t("kube.localResetConfirm")),
                    "kube.localReset",
                )?;
                let new = ui.work(&ui.t("kube.localResetting"), |_| {
                    kube::reset_context(&cluster.context)
                })?;
                ui.json("kube.localTitle", &new)
            }
            _ => {
                ui.confirm(
                    &format!("{} · {}", cluster.context, ui.t("kube.localRemoveConfirm")),
                    "action.remove",
                )?;
                ui.work(&ui.t("kube.localRemoving"), |_| {
                    kube::remove_context(&cluster.context)
                })
            }
        }
    } else {
        let vm = cfg!(target_os = "macos")
            && ui.menu(
                "kube.localTitle",
                &["kube.localPodbagVm", "kube.localDockerEngine"],
            )? == 0;
        let version = ui.field("kube.localVersion", "")?;
        let nodes = ui
            .field("kube.localNodes", "1")?
            .trim()
            .parse()
            .map_err(|_| Error::Failed("Invalid node count".into()))?;
        let version = Some(version.trim().to_owned());
        ui.confirm(
            &format!(
                "{} · {}: {nodes}",
                ui.t("kube.localTitle"),
                ui.t("kube.localNodes")
            ),
            "kube.localCreate",
        )?;
        let result = ui.work(&ui.t("kube.localCreating"), |_| {
            if vm {
                kube::create_on_vm(version, nodes)
            } else {
                kube::create(version, nodes)
            }
        })?;
        ui.json("kube.localTitle", &result)
    }
}

pub fn buildx(ui: &mut Screen, target: &Target) -> Result<()> {
    use builders::{Action, Availability};
    loop {
        let catalog = ui.work(&ui.t("builders.loading"), |_| builders::list(target))?;
        let reason = match catalog.availability {
            Availability::NonLocal => Some("builders.nonLocal"),
            Availability::MissingDocker => Some("builders.missingDocker"),
            Availability::MissingBuildx => Some("builders.missingBuildx"),
            Availability::Ready if catalog.builders.is_empty() => Some("builders.empty"),
            Availability::Ready => None,
        };
        if let Some(key) = reason {
            return ui.message(&ui.t("settings.builders"), &ui.t(key));
        }
        let scope = catalog
            .scope
            .as_deref()
            .ok_or_else(|| Error::Failed("builders.nonLocal".into()))?;
        let rows = catalog
            .builders
            .iter()
            .map(|b| {
                format!(
                    "{} · {} {}",
                    b.name,
                    b.driver,
                    if b.current {
                        ui.t("builders.current")
                    } else {
                        String::new()
                    }
                )
            })
            .collect::<Vec<_>>();
        let mut title = ui
            .t("builders.context")
            .replace("{context}", catalog.context.as_deref().unwrap_or(""));
        if catalog.outside_scope {
            title.push_str(&format!(" · {}", ui.t("builders.outsideScope")));
        }
        let b = &catalog.builders[ui.pick(&title, &rows)?];
        let info = ui.work(&ui.t("builders.loading"), |_| {
            builders::inspect(target, scope, &b.name)
        })?;
        let mut keys = vec!["action.inspect"];
        if !b.current {
            keys.push("builders.select");
        }
        if b.managed {
            keys.push(if info.nodes.iter().any(|n| n.status == "running") {
                "action.stop"
            } else {
                "action.start"
            });
            keys.push("action.remove");
        }
        let key = keys[ui.pick(&b.name, &keys.iter().map(|k| ui.t(k)).collect::<Vec<_>>())?];
        let action = match key {
            "action.inspect" => {
                ui.json("settings.builders", &info)?;
                continue;
            }
            "builders.select" => Action::Select,
            "action.start" => Action::Start,
            "action.stop" => Action::Stop,
            _ => {
                ui.confirm(
                    &ui.t("builders.removeConfirm").replace("{name}", &b.name),
                    "action.remove",
                )?;
                Action::Remove
            }
        };
        ui.work(&ui.t("builders.working"), |_| {
            builders::act(target, scope, &b.name, action)
        })?;
    }
}

pub fn models(ui: &mut Screen, runner: &model::ModelRunner) -> Result<()> {
    use model::{Action, Reply};
    let dir = directory("models")?;
    let mut action = Action::Status;
    loop {
        let title = ui.t(&format!("models.progress.{}", action.name()));
        let stop = || runner.stop();
        let cancel: Option<&dyn Fn()> =
            matches!(action, Action::Pull { .. } | Action::Run { .. }).then_some(&stop);
        let result = ui.work_until(&title, cancel, |_| {
            runner
                .action(action, &dir)
                .map_err(|e| format!("models.error.{}", e.kind))
        })?;
        let status = match result {
            Reply::Generation(g) => {
                ui.message(&ui.t("models.response"), &g.response)?;
                action = Action::Status;
                continue;
            }
            Reply::Status(s) => s,
        };
        if !status.running {
            ui.menu("models.stopped", &["models.start"])?;
            action = Action::Start;
            continue;
        }
        let mut rows = vec![ui.t("models.pull"), ui.t("models.stop")];
        rows.extend(status.models.iter().map(|m| {
            format!(
                "{} · {} · {}",
                m.name,
                podbag::image::human_size(m.size),
                ui.t(if m.loaded {
                    "models.loaded"
                } else {
                    "models.idle"
                })
            )
        }));
        action = match ui.pick(
            &format!("{} · {}", ui.t("models.running"), status.version),
            &rows,
        )? {
            0 => Action::Pull {
                model: ui.field("models.registryName", "")?,
            },
            1 => Action::Stop,
            i => {
                let m = &status.models[i - 2];
                if m.loaded && ui.menu("models.model", &["models.run", "models.unload"])? == 1 {
                    Action::Unload {
                        model: m.name.clone(),
                    }
                } else {
                    let prompt = ui.input(&ui.t("models.prompt"), "", false, true)?;
                    Action::Run {
                        model: m.name.clone(),
                        prompt,
                    }
                }
            }
        };
    }
}

fn extension_error(e: extensions::Failure) -> Error {
    Error::Failed(format!("extensions.error.{}", e.kind))
}

pub fn addons(ui: &mut Screen, target: &Target) -> Result<()> {
    use extensions::Action;
    let dir = directory("extensions")?;
    let mut action = Action::List;
    loop {
        let installed = extensions::apply(&dir, action).map_err(extension_error)?;
        let mut rows = vec![ui.t("extensions.install")];
        rows.extend(installed.iter().map(|e| {
            format!(
                "{} · {} · {}",
                e.manifest.name,
                e.manifest.version,
                ui.t(if e.enabled {
                    "extensions.enabled"
                } else {
                    "extensions.disabled"
                })
            )
        }));
        let i = ui.pick(&ui.t("nav.extensions"), &rows)?;
        if i == 0 {
            let path = ui.field("extensions.manifestPath", "")?;
            action = extensions::install_file(Path::new(&path)).map_err(extension_error)?;
            ui.confirm(&path, "extensions.install")?;
            continue;
        }
        let ext = &installed[i - 1];
        let id = ext.manifest.id.clone();
        let mut keys = vec![if ext.enabled {
            "extensions.disable"
        } else {
            "extensions.enable"
        }];
        if ext.enabled {
            keys.push("extensions.view");
            if ext.manifest.requests_summary() {
                keys.push("extensions.permission");
            }
        }
        keys.push("action.remove");
        let title = format!("{} · {}", ext.manifest.name, ext.manifest.description);
        let key = keys[ui.pick(&title, &keys.iter().map(|k| ui.t(k)).collect::<Vec<_>>())?];
        action = match key {
            "extensions.view" => {
                extension_view(ui, target, ext)?;
                Action::List
            }
            "extensions.permission" => Action::SetEngineSummary {
                id,
                allow: ui.yes_no("extensions.permission", ext.engine_summary)?,
            },
            "action.remove" => {
                ui.confirm(
                    &ui.t("extensions.confirmRemove")
                        .replace("{name}", &ext.manifest.name),
                    key,
                )?;
                Action::Remove { id }
            }
            _ => Action::SetEnabled {
                id,
                enabled: !ext.enabled,
            },
        }
    }
}

fn extension_view(ui: &mut Screen, target: &Target, ext: &extensions::Installed) -> Result<()> {
    use extensions::Block;
    let mut lines = Vec::new();
    for block in &ext.manifest.content {
        match block {
            Block::Heading { text } | Block::Text { text } | Block::Code { text } => {
                lines.push(text.clone())
            }
            Block::List { items } => lines.extend(items.iter().map(|s| format!("• {s}"))),
            Block::EngineSummary {} if !ext.engine_summary => {
                lines.push(ui.t("extensions.noGrant"))
            }
            Block::EngineSummary {} => {
                let client = Client::new(target.endpoint.clone());
                let counts = ui.work(&ui.t("extensions.engineSummary"), |_| {
                    Ok([
                        client.containers().map_err(|e| e.message)?.len(),
                        client.images().map_err(|e| e.message)?.len(),
                        client.volumes().map_err(|e| e.message)?.len(),
                        client.networks().map_err(|e| e.message)?.len(),
                    ])
                });
                match counts {
                    Ok(counts) => {
                        for (key, n) in [
                            "nav.containers",
                            "nav.images",
                            "nav.volumes",
                            "nav.networks",
                        ]
                        .iter()
                        .zip(counts)
                        {
                            lines.push(format!("{}: {n}", ui.t(key)));
                        }
                    }
                    Err(Error::Failed(_)) => lines.push(ui.t("extensions.engineOffline")),
                    Err(e) => return Err(e),
                }
            }
        }
    }
    ui.message(&ext.manifest.name, &lines.join("\n"))
}
