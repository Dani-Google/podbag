//! Manage the same local cluster as Desktop, independently of the browsing context.
use super::dialog::{Error, Result, Screen};
use podbag::dashboard::local_kubernetes::{self as local, LocalAction, LocalCluster, Runtime};

pub fn open(ui: &mut Screen) -> Result<()> {
    loop {
        let status = local::status();
        let local_key = if matches!(status, Ok(None)) {
            "kube.installTitle"
        } else {
            "kube.manageLocal"
        };
        if ui.menu("nav.kubernetes", &[local_key, "kube.resources"])? == 1 {
            return super::resources::cluster(ui, false);
        }
        let (action, progress) = match status? {
            None => (create_form(ui)?, "kube.localCreating"),
            Some(cluster) => manage(ui, &cluster)?,
        };
        let cluster = ui.timed_work(&ui.t(progress), move || local::change(action))?;
        match cluster {
            Some(cluster) => ui.message(&ui.t("kube.localProvisioned"), &cluster.context)?,
            None => ui.message(&ui.t("kube.localTitle"), &ui.t("kube.localRemoved"))?,
        }
    }
}

fn create_form(ui: &mut Screen) -> Result<LocalAction> {
    let managed_vm = cfg!(target_os = "macos")
        && ui.menu(
            "settings.engine",
            &["kube.localPodbagVm", "kube.localDockerEngine"],
        )? == 0;
    let runtime = if local::podbag_runtime_possible(managed_vm)
        && ui.menu(
            "kube.localRuntime",
            &["kube.localRuntimeContainerd", "kube.localRuntimePodbag"],
        )? == 1
    {
        Runtime::Podbag
    } else {
        Runtime::Containerd
    };
    let version_label = format!(
        "{} ({})",
        ui.t("kube.localVersion"),
        ui.t("kube.localDefault")
    );
    let version = ui.input(&version_label, "", false, false)?;
    let version = version.trim();
    let nodes_label = format!("{} (1–255)", ui.t("kube.localNodes"));
    let nodes = ui.input(&nodes_label, "1", false, false)?;
    let nodes = nodes
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::Failed(nodes_label.clone()))?;
    let version_text = if version.is_empty() {
        ui.t("kube.localDefault")
    } else {
        version.to_owned()
    };
    let mut summary = format!(
        "{} · {}: {nodes} · {version_text}",
        ui.t("kube.installTitle"),
        ui.t("kube.localNodes")
    );
    if runtime == Runtime::Podbag {
        summary = format!("{summary} · {}", ui.t("kube.localRuntimePodbag"));
    }
    ui.confirm(&summary, "kube.localCreate")?;
    Ok(LocalAction::Create {
        version: (!version.is_empty()).then(|| version.to_owned()),
        nodes,
        managed_vm,
        runtime,
    })
}

fn manage(ui: &mut Screen, cluster: &LocalCluster) -> Result<(LocalAction, &'static str)> {
    let state = if cluster.ready {
        "kube.localProvisioned"
    } else {
        "kube.localIncomplete"
    };
    let mut title = format!(
        "{} · {} · {}: {}",
        cluster.context,
        ui.t(state),
        ui.t("kube.localNodes"),
        cluster.nodes
    );
    if cluster.runtime == Runtime::Podbag {
        title = format!("{title} · {}: Podbag", ui.t("kube.localRuntime"));
    }
    let actions = ["action.inspect", "kube.localReset", "action.remove"];
    let rows = actions.map(|key| ui.t(key));
    let i = loop {
        let selected = ui.pick(&title, &rows)?;
        if selected != 0 {
            break selected;
        }
        ui.json("kube.localTitle", cluster)?;
    };
    let (action, confirm, progress) = if i == 1 {
        (
            LocalAction::Reset(cluster.context.clone()),
            "kube.localResetConfirm",
            "kube.localResetting",
        )
    } else {
        (
            LocalAction::Remove(cluster.context.clone()),
            "kube.localRemoveConfirm",
            "kube.localRemoving",
        )
    };
    ui.confirm(
        &format!("{} · {}", cluster.context, ui.t(confirm)),
        actions[i],
    )?;
    Ok((action, progress))
}
