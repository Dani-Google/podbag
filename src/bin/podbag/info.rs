use serde_json::Value;

pub fn run(json: bool) -> i32 {
    let info = match podbag::paths::dirs().and_then(|dirs| podbag::api::system::engine_info(&dirs))
    {
        Ok(info) => info,
        Err(e) => return crate::image::report(&e),
    };
    if json {
        println!("{info}");
        return 0;
    }

    for (label, value) in [
        ("Server Version", &info["ServerVersion"]),
        ("Containers", &info["Containers"]),
        ("  Running", &info["ContainersRunning"]),
        ("  Paused", &info["ContainersPaused"]),
        ("  Stopped", &info["ContainersStopped"]),
        ("Images", &info["Images"]),
        ("Storage Driver", &info["Driver"]),
        ("Data Directory", &info["DockerRootDir"]),
        ("Operating System", &info["OperatingSystem"]),
        ("Kernel Version", &info["KernelVersion"]),
        ("Architecture", &info["Architecture"]),
        ("CPUs", &info["NCPU"]),
        ("Swarm", &info["Swarm"]["LocalNodeState"]),
    ] {
        match value {
            Value::String(s) => println!("{label}: {s}"),
            _ => println!("{label}: {value}"),
        }
    }
    if let Some(bytes) = info["MemTotal"].as_u64() {
        println!("Total Memory: {}", podbag::stats::binary_size(bytes));
    }
    0
}
