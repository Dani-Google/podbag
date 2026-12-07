"""Export numeric observations from a private run directory, after cleanup."""

import argparse
import json
from pathlib import Path
from statistics import median

ROOTS = ("dev-seoul", "prod-seoul", "prod-tokyo")
METHODS = ("aws", "cli", "docker", "podbag", "dedup")
LABELS = ("AWS CLI", "Terraform CLI", "Docker", "PODBAG", "PODBAG + links")
MIB = 1024**2


def load(path):
    return json.loads(path.read_text())


def collect(directory):
    def record(name):
        return load(directory / name)

    rows = []
    for method in METHODS:
        for root in ROOTS:
            sample = record(f"{root}/{method}.sample")
            v = sample["validation"]
            if (sample["root"], sample["method"]) != (root, method):
                raise ValueError("Sample identifier mismatch")
            if (
                v["http_status"],
                v["healthy_targets"],
                v["fargate_tasks"],
                v["image_digest_ok"],
            ) != (200, 2, 2, True):
                raise ValueError("Application validation incomplete")
            if len(v["task_observations"]) != 2 or not all(
                p["pid1_rss_bytes"] > 0 for p in v["task_observations"]
            ):
                raise ValueError("Missing current task metrics")
            rows.append(sample)
    cleanup = record("audit.json")
    if any(
        c
        for v in cleanup.values()
        for c in (v.values() if isinstance(v, dict) else [v])
    ):
        raise ValueError("Resource audit incomplete")
    return {
        "units": {"storage": "bytes", "duration": "seconds"},
        "environment": record("environment.json")
        if (directory / "environment.json").exists()
        else None,
        "aws_cli_installation": record("aws-installation.json")
        if (directory / "aws-installation.json").exists()
        else None,
        "terraform": "1.10.0",
        "aws_provider": "5.0.0",
        "foundations": {
            r: {k: record(f"{r}/{k}.json") for k in ("foundation", "destroy")}
            for r in ROOTS
        },
        "regional_compressed_image_bytes": {
            r: record(f"{r}.imagesize")["size"]
            for r in ("ap-northeast-1", "ap-northeast-2")
        },
        "provider_mirrors": {m: record(m + ".cache") for m in METHODS if m != "aws"},
        "docker_hard_link_control": record("docker-links-control.json")
        if (directory / "docker-links-control.json").exists()
        else None,
        "service_cycles": rows,
        "cleanup": cleanup,
        "task_definition_revisions_pending_aws_deletion_at_audit": record(
            "task-definition-deletions.json"
        ),
    }


def summaries(result):
    for name, m in zip(LABELS, METHODS):
        rows = [r for r in result["service_cycles"] if r["method"] == m]
        mirrors = result["provider_mirrors"].get(m)
        memory = "inspect" if m == "aws" else "plan"
        yield (
            name,
            mirrors["disk_bytes"] / MIB if mirrors else None,
            mirrors["after"]["resident_bytes"] / MIB if mirrors else None,
            median(r[memory]["peak_rss_bytes"] for r in rows) / MIB,
            median(r["create_to_http_s"] for r in rows),
            median(r["delete_to_absent_s"] for r in rows),
        )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument(
        "input", type=Path, help="Private job directory or an exported JSON file"
    )
    p.add_argument("--export", type=Path, help="Write the public measurement record")
    args = p.parse_args()
    data = collect(args.input) if args.input.is_dir() else load(args.input)
    if args.export:
        args.export.write_text(json.dumps(data, indent=2) + "\n")
    print("Seoul and Tokyo | ECS Fargate | three independent roots")
    columns = ("Mirror MiB", "Cache MiB", "Peak RSS MiB", "Ready s", "Delete s")
    print(f"{'Method':<18}" + "".join(f"{column:>14}" for column in columns))
    for name, *values in summaries(data):
        print(
            f"{name:<18}"
            + "".join(
                f"{v:>14,.2f}" if v is not None else f"{'n/a':>14}" for v in values
            )
        )
    n = len(data["service_cycles"])
    print(
        f"Verified cycles: {n} | HTTP 200 | two healthy targets per cycle | cleanup audit passed"
    )


if __name__ == "__main__":
    main()
