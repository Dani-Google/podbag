//! Host-side Terraform CLI and disk usage output shared with the terminal dashboard.
use crate::preferences::Appearance;
use podbag::terraform::{self, Action, MirrorUsage, mib};
use std::path::Path;

pub fn command(action: Action, project: &Path, version: &str) -> i32 {
    let run = std::path::absolute(project)
        .map_err(|e| e.to_string())
        .and_then(|path| terraform::run(&podbag::client::podbag_program(), &path, version, action));
    match run {
        Ok(reply) => {
            print!("{}", reply.log);
            if let Some(usage) = reply.usage {
                println!("\n{}", report(usage, &Appearance::load()));
            }
            0
        }
        Err(error) => {
            eprintln!("podbag: {error}");
            1
        }
    }
}

pub fn report(usage: MirrorUsage, look: &Appearance) -> String {
    let files = usage.project_file_bytes;
    let disk = usage.allocated_bytes;
    let scale = files.max(disk);
    let bar = |bytes: u64| {
        let filled = if scale == 0 {
            0
        } else {
            (24. * bytes as f64 / scale as f64).round() as usize
        };
        format!("[{}{}]", "#".repeat(filled), "-".repeat(24 - filled))
    };
    let label = look.text(if disk > files {
        "tf.overhead"
    } else {
        "tf.savings"
    });
    let percent = usage
        .percent_change()
        .map_or(String::new(), |p| format!(" ({p})"));
    format!(
        "{}\n{label}  {}{percent}\n{}\n{}  {}\n{}\n{}  {}",
        look.text("tf.usageScope"),
        mib(files.abs_diff(disk)),
        look.text("tf.logical"),
        bar(files),
        mib(files),
        look.text("tf.allocated"),
        bar(disk),
        mib(disk)
    )
}
