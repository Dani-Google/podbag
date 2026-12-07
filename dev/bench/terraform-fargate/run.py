"""Live measurement driver. Keep the private run directory until audit succeeds."""

import argparse
import concurrent.futures as cf
import hashlib
import ipaddress
import json
import os
import re
import shutil
import subprocess
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
P = argparse.ArgumentParser()
P.add_argument(
    "action",
    choices=("bootstrap", "foundation", "mirrors", "compare", "destroy", "audit"),
)
P.add_argument("job", type=Path)
P.add_argument("--context", help="Dedicated Docker context used for this run")
P.add_argument("--terraform", default="terraform")
P.add_argument(
    "--aws-install",
    type=Path,
    help="Optional directory containing only the AWS CLI installation",
)
P.add_argument("--code", type=Path, default=HERE / "infra")
P.add_argument("--only", choices=("dev-seoul", "prod-seoul", "prod-tokyo"))
P.add_argument(
    "--client-ip",
    type=ipaddress.IPv4Address,
    help="Public IPv4 address used by the HTTP validation client",
)
A = P.parse_args()
if A.action in ("bootstrap", "mirrors", "compare") and not A.context:
    P.error("--context is required for this action")
if A.only and A.action not in ("foundation", "destroy"):
    P.error("--only applies to foundation or destroy")
J = A.job.resolve()
ID = "pbfg-" + hashlib.sha256(J.name.encode()).hexdigest()[:8]
ROOTS = {
    "dev-seoul": ("ap-northeast-2", "10.71.0.0/16"),
    "prod-seoul": ("ap-northeast-2", "10.72.0.0/16"),
    "prod-tokyo": ("ap-northeast-1", "10.73.0.0/16"),
}
REGIONS = sorted({r for r, c in ROOTS.values()})
IMAGE = "docker.io/hashicorp/terraform:1.10.0"
TOOLS = ("aws", "cli", "docker", "podbag", "dedup")
BASE = dict(os.environ, AWS_PAGER="", CHECKPOINT_DISABLE="1", TF_IN_AUTOMATION="1")
MSG = threading.Lock()
SESSION = threading.Lock()


def put(path, data):
    tmp = path.with_suffix(".writing")
    tmp.write_text(json.dumps(data, indent=2) + "\n")
    tmp.replace(path)


def read(path):
    return json.loads(path.read_text())


def say(*s):
    with MSG:
        print(*s, flush=True)


def cmd(args, cwd=None, extra=None, expect=(0,), timeout=1500, stdin=None):
    p = subprocess.run(
        [str(x) for x in args],
        check=False,
        input=stdin,
        text=True,
        cwd=cwd,
        env=dict(BASE, **(extra or {})),
        capture_output=True,
        timeout=timeout,
    )
    if p.returncode not in expect:
        raise RuntimeError(
            f"{Path(str(args[0])).name} exit {p.returncode}: {(p.stderr or p.stdout)[-2400:]}"
        )
    return p.stdout, p.stderr


def api(r, service, op, *args):
    s, _ = cmd(["aws", "--region", r, service, op, *args, "--output", "json"])
    return json.loads(s) if s.strip() else {}


def eng(t):
    return ["docker", "--context", A.context] if t == "docker" else ["podbag"]


def vol(t):
    return ID + ("-docker" if t == "docker" else "-podbag")


def spec(root):
    return read(J / root / "terraform.tfvars.json")


def ident():
    return api(REGIONS[0], "sts", "get-caller-identity")["Account"]


def session():
    path = J / "auth/session"
    with SESSION:
        if not path.exists() or time.time() - path.stat().st_mtime > 1800:
            amt = json.loads(
                cmd(["aws", "configure", "export-credentials", "--format", "process"])[
                    0
                ]
            )
            if not amt.get("SessionToken"):
                amt = api(
                    REGIONS[0], "sts", "get-session-token", "--duration-seconds", "3600"
                )["Credentials"]
            tmp = path.with_suffix(".new")
            with open(tmp, "w", opener=lambda p, f: os.open(p, f, 0o600)) as f:
                f.write("[default]\n")
                f.writelines(
                    k + "=" + amt[v] + "\n"
                    for k, v in [
                        ("aws_access_key_id", "AccessKeyId"),
                        ("aws_secret_access_key", "SecretAccessKey"),
                        ("aws_session_token", "SessionToken"),
                    ]
                )
            tmp.replace(path)
    return path


def bootstrap():
    say("Run ID", ID)
    acct = ident()
    ip = A.client_ip or ipaddress.IPv4Address(
        cmd(
            [
                "curl",
                "--noproxy",
                "*",
                "--max-time",
                "12",
                "-fsS",
                "https://checkip.amazonaws.com",
            ]
        )[0].strip()
    )
    (J / "auth/docker").mkdir(exist_ok=True)
    host = read_config_socket()
    docker = ["docker", "--config", J / "auth/docker", "--host", host]
    for reg in REGIONS:
        name = ID
        repo = (
            read(J / (reg + ".repo"))
            if (J / (reg + ".repo")).exists()
            else api(
                reg,
                "ecr",
                "create-repository",
                "--repository-name",
                name,
                "--image-tag-mutability",
                "IMMUTABLE",
                "--tags",
                "Key=BenchmarkRun,Value=" + ID,
            )["repository"]
        )
        if repo["registryId"] != acct or repo["repositoryName"] != ID:
            raise RuntimeError("Repository target does not match this account and run")
        put(J / (reg + ".repo"), repo)
        uri = repo["repositoryUri"]
        pwd = cmd(["aws", "--region", reg, "ecr", "get-login-password"])[0]
        cmd(
            [
                *docker,
                "login",
                "--username",
                "AWS",
                "--password-stdin",
                uri.split("/")[0],
            ],
            stdin=pwd,
        )
        cmd([*docker, "tag", "tf-fargate-bench:local", uri + ":health-v2"])
        cmd([*docker, "push", uri + ":health-v2"])
        image = api(
            reg,
            "ecr",
            "describe-images",
            "--repository-name",
            name,
            "--image-ids",
            "imageTag=health-v2",
        )["imageDetails"][0]
        digest = image["imageDigest"]
        put(
            J / (reg + ".imagesize"),
            {
                "size": image["imageSizeInBytes"],
                "type": image["imageManifestMediaType"],
            },
        )
        zones = api(
            reg,
            "ec2",
            "describe-availability-zones",
            "--filters",
            "Name=state,Values=available",
            "Name=zone-type,Values=availability-zone",
        )["AvailabilityZones"]
        for root, (r, cidr) in ROOTS.items():
            if r != reg:
                continue
            d = J / root
            shutil.copytree(A.code, d, dirs_exist_ok=True)
            put(
                d / "terraform.tfvars.json",
                {
                    "region": r,
                    "account": acct,
                    "name": ID + "-" + root,
                    "run": ID,
                    "zones": sorted(x["ZoneName"] for x in zones)[:2],
                    "cidr": cidr,
                    "client": str(ip) + "/32",
                    "image": uri + "@" + digest,
                    "repository_arn": repo["repositoryArn"],
                },
            )
        say("immutable ECR image prepared", reg, digest)


def read_config_socket():
    return cmd(
        [
            "docker",
            "context",
            "inspect",
            A.context,
            "--format",
            "{{.Endpoints.docker.Host}}",
        ]
    )[0].strip()


def cfg(path):
    return (
        "provider_installation {\n filesystem_mirror {\n path = "
        + json.dumps(str(path))
        + "\n }\n}\n"
    )


def bench_tf(root, tool, op, params, expected=(0,), profile=True):
    d = J / root
    native = tool == "cli"
    cred = session()
    config = d / ("config-" + tool + ".tfrc")
    if native:
        config.write_text(cfg(J / "native" / root))
        env = {
            "TF_CLI_CONFIG_FILE": str(config),
            "TF_DATA_DIR": str(d / (".data-" + tool)),
            "AWS_SHARED_CREDENTIALS_FILE": str(cred),
            "AWS_CONFIG_FILE": "/dev/null",
            "AWS_PROFILE": "default",
        }
        argv = ([J / "bin/mac", "run"] if profile else []) + [A.terraform, op, *params]
    else:
        env = {}
        config.write_text(
            cfg(
                ("/store/dedup/mirrors/" if tool == "dedup" else "/store/plain/") + root
            )
        )
        argv = [
            *eng(tool),
            "run",
            "--rm",
            "-v",
            f"{d}:/work",
            "-v",
            f"{vol(tool)}:/store:ro",
            "-v",
            f"{J}/bin:/probe:ro",
            "-v",
            f"{cred}:/run/session:ro",
            "-w",
            "/work",
            "-e",
            "TF_DATA_DIR=/work/.data-" + tool,
            "-e",
            "TF_CLI_CONFIG_FILE=/work/" + config.name,
            "-e",
            "AWS_SHARED_CREDENTIALS_FILE=/run/session",
            "-e",
            "AWS_EC2_METADATA_DISABLED=true",
            "-e",
            "CHECKPOINT_DISABLE=1",
            "--entrypoint",
            "/probe/linux" if profile else "/bin/terraform",
            IMAGE,
        ]
        argv += (["run", "/bin/terraform"] if profile else []) + [op, *params]
    start = time.monotonic()
    out, err = cmd(argv, d, env, expected)
    duration = round(time.monotonic() - start, 3)
    stats = (
        json.loads(re.search(r"^PROBE (\{.*\})$", err, re.MULTILINE)[1])
        if profile
        else {}
    )
    return out, dict(seconds=duration, **stats)


def native(root, *args):
    d = J / root
    # This maintenance runner uses the pre-verified native provider mirror.
    config = d / "maintenance.tfrc"
    config.write_text(cfg(J / "native" / root))
    return cmd(
        [A.terraform, *args],
        d,
        {"TF_CLI_CONFIG_FILE": str(config), "TF_DATA_DIR": str(d / ".maintenance")},
    )[0]


def foundation(root):
    d = J / root
    native(
        root,
        "init",
        "-backend=false",
        "-input=false",
        "-lockfile=readonly",
        "-no-color",
    )
    start = time.monotonic()
    out = native(root, "apply", "-input=false", "-auto-approve", "-no-color")
    summary = re.search(r"Apply complete! Resources: ([^\n]+)", out)
    outputs = json.loads(native(root, "output", "-json", "bench"))
    put(d / "outputs.json", outputs)
    put(
        d / "foundation.json",
        {"seconds": round(time.monotonic() - start, 3), "summary": summary[1]},
    )
    say(root, "foundation", summary[1])


def disk(path):
    return int(cmd(["du", "-sk", path])[0].split()[0]) * 1024


def mirrors():
    for root in ROOTS:
        dest = J / "native" / root
        if not dest.exists():

            def copy(src, dst):
                with open(src, "rb") as a, open(dst, "wb") as b:
                    shutil.copyfileobj(a, b, 1 << 20)
                shutil.copymode(src, dst)
                return dst

            shutil.copytree(
                J / "versions/.terraform/providers", dest, copy_function=copy
            )
    for t in ("docker", "podbag"):
        cmd([*eng(t), "volume", "create", vol(t)])
        script = """
cd /tmp; mkdir seed; cd seed; cp /input/providers.tf /input/.terraform.lock.hcl .
terraform init -backend=false -input=false -lockfile=readonly >/dev/null
p=$(find .terraform/providers -name 'terraform-provider-aws*' -type f)
for name in dev-seoul prod-seoul prod-tokyo; do
 mkdir -p /store/plain/$name
 cp -Rp .terraform/providers/. /store/plain/$name/
 if test "$1" = podbag; then sh /tools/publish.sh "$(dirname "$p")" /store/dedup "$name"; fi
done
sync
"""
        cmd(
            [
                *eng(t),
                "run",
                "--rm",
                "-v",
                f"{vol(t)}:/store",
                "-v",
                f"{J}/versions:/input:ro",
                "-v",
                f"{HERE}/tools:/tools:ro",
                "--entrypoint",
                "/bin/sh",
                IMAGE,
                "-ec",
                script,
                "seed",
                t,
            ]
        )
        say(t, "mirrors ready")


def resident(t, evict=False):
    if t == "cli":
        return json.loads(cmd([J / "bin/mac", "cache", J / "native"])[0]), disk(
            J / "native"
        )
    path = "/store/dedup" if t == "dedup" else "/store/plain"
    base = [
        *eng(t),
        "run",
        "--rm",
        "--network",
        "none",
        "-v",
        f"{vol(t)}:/store:ro",
        "-v",
        f"{J}/bin:/probe:ro",
    ]
    a = json.loads(
        cmd(
            [
                *base,
                "--entrypoint",
                "/probe/linux",
                IMAGE,
                "evict" if evict else "cache",
                path,
            ]
        )[0]
    )
    b = int(cmd([*base, "--entrypoint", "du", IMAGE, "-sk", path])[0].split()[0]) * 1024
    return a, b


def topo(root):
    return spec(root), read(J / root / "outputs.json")


def aws_service(root):
    v, o = topo(root)
    return {
        "cluster": o["cluster"],
        "serviceName": v["name"],
        "taskDefinition": o["task"],
        "desiredCount": 2,
        "launchType": "FARGATE",
        "platformVersion": "1.4.0",
        "enableECSManagedTags": True,
        "deploymentConfiguration": {
            "deploymentCircuitBreaker": {"enable": True, "rollback": False}
        },
        "loadBalancers": [
            {
                "targetGroupArn": o["target"],
                "containerName": "app",
                "containerPort": 8080,
            }
        ],
        "networkConfiguration": {
            "awsvpcConfiguration": {
                "subnets": o["subnets"],
                "securityGroups": [o["sg"]],
                "assignPublicIp": "DISABLED",
            }
        },
        "tags": [{"key": "BenchmarkRun", "value": ID}],
    }


def service_state(root):
    v, o = topo(root)
    ans = api(
        v["region"],
        "ecs",
        "describe-services",
        "--cluster",
        o["cluster"],
        "--services",
        v["name"],
    )
    return ans["services"][0] if ans["services"] else {}


def aws_measure(root, op, params):
    reg = ROOTS[root][0]
    start = time.monotonic()
    stdout, err = cmd(
        [
            J / "bin/mac",
            "run",
            "aws",
            "ecs",
            op,
            "--region",
            reg,
            *params,
            "--output",
            "json",
        ]
    )
    return json.loads(stdout or "{}"), dict(
        seconds=round(time.monotonic() - start, 3),
        **json.loads(re.search(r"^PROBE (\{.*\})$", err, re.MULTILINE)[1]),
    )


def task_samples(region, group, tasks):
    # Bind the application evidence to this deployment, even when service names repeat.
    streams = ["app/app/" + task["taskArn"].rsplit("/", 1)[-1] for task in tasks]
    deadline = time.monotonic() + 100
    while time.monotonic() < deadline:
        events = api(
            region,
            "logs",
            "filter-log-events",
            "--log-group-name",
            group,
            "--log-stream-names",
            *streams,
            "--filter-pattern",
            '"PBFG_READY"',
        )["events"]
        points = {}
        for event in events:
            prefix = "PBFG_READY "
            if event["message"].startswith(prefix):
                metrics = json.loads(event["message"][len(prefix) :])
                if metrics.get("pid1_rss_bytes", 0) > 0:
                    points[event["logStreamName"]] = metrics
        if all(stream in points for stream in streams):
            return [points[stream] for stream in sorted(streams)]
        time.sleep(3)
    raise RuntimeError("Could not confirm the HTTP self-check for both current tasks")


def wait_ready(root):
    v, o = topo(root)
    deadline = time.monotonic() + 500
    while time.monotonic() < deadline:
        s = service_state(root)
        dep = s.get("deployments", [])
        if any(x.get("rolloutState") == "FAILED" for x in dep):
            raise RuntimeError(
                root
                + " rollout failed: "
                + str([x["message"] for x in s.get("events", [])[:3]])
            )
        if s.get("runningCount") == 2:
            health = api(
                v["region"],
                "elbv2",
                "describe-target-health",
                "--target-group-arn",
                o["target"],
            )["TargetHealthDescriptions"]
            healthy = [x for x in health if x["TargetHealth"]["State"] == "healthy"]
            if len(healthy) == 2:
                tasks = api(
                    v["region"],
                    "ecs",
                    "list-tasks",
                    "--cluster",
                    o["cluster"],
                    "--service-name",
                    v["name"],
                )["taskArns"]
                desc = api(
                    v["region"],
                    "ecs",
                    "describe-tasks",
                    "--cluster",
                    o["cluster"],
                    "--tasks",
                    *tasks,
                )["tasks"]
                if len(desc) != 2 or any(
                    x["containers"][0].get("imageDigest") != v["image"].split("@")[1]
                    for x in desc
                ):
                    raise RuntimeError("task image mismatch")
                points = task_samples(v["region"], o["logs"], desc)
                return {
                    "http_status": 200,
                    "task_observations": points,
                    "http_check": "ALB /healthz matcher 200 and per-task loopback body",
                    "healthy_targets": 2,
                    "task_az_count": len({x["availabilityZone"] for x in desc}),
                    "fargate_tasks": len(desc),
                    "image_digest_ok": True,
                }
        time.sleep(5)
    raise RuntimeError(
        "health timeout " + root + " " + str(service_state(root).get("events", [])[:3])
    )


def wait_gone(root):
    deadline = time.monotonic() + 450
    while time.monotonic() < deadline:
        if service_state(root).get("status", "INACTIVE") == "INACTIVE":
            v, o = topo(root)
            if not api(
                v["region"],
                "elbv2",
                "describe-target-health",
                "--target-group-arn",
                o["target"],
            )["TargetHealthDescriptions"]:
                return
        time.sleep(5)
    raise RuntimeError("service deletion timeout " + root)


def cycle(root, t):
    v, o = topo(root)
    row = {"root": root, "region": v["region"], "method": t}
    if t == "aws":
        _, row["inspect"] = aws_measure(
            root,
            "describe-services",
            ["--cluster", o["cluster"], "--services", v["name"]],
        )
    else:
        _, row["init"] = bench_tf(
            root, t, "init", ["-input=false", "-lockfile=readonly", "-no-color"]
        )
        out, row["plan"] = bench_tf(
            root,
            t,
            "plan",
            [
                "-input=false",
                "-out=service.tfplan",
                "-refresh=false",
                "-var=enabled=true",
                "-detailed-exitcode",
                "-no-color",
            ],
            (2,),
        )
        if "Plan: 1 to add, 0 to change, 0 to destroy." not in out:
            raise RuntimeError("unexpected plan: " + out[-500:])
    start = time.monotonic()
    if t == "aws":
        _, row["create_command"] = aws_measure(
            root, "create-service", ["--cli-input-json", json.dumps(aws_service(root))]
        )
    else:
        _, row["create_command"] = bench_tf(
            root, t, "apply", ["-input=false", "-no-color", "service.tfplan"]
        )
    row["validation"] = wait_ready(root)
    row["create_to_http_s"] = round(time.monotonic() - start, 3)
    say(root, t, "verified HTTP 200, two healthy targets and matching image digests")
    start = time.monotonic()
    if t == "aws":
        _, row["delete_command"] = aws_measure(
            root,
            "delete-service",
            ["--cluster", o["cluster"], "--service", v["name"], "--force"],
        )
    else:
        _, row["delete_command"] = bench_tf(
            root,
            t,
            "apply",
            [
                "-input=false",
                "-auto-approve",
                "-no-color",
                "-refresh=false",
                "-var=enabled=false",
            ],
        )
    wait_gone(root)
    row["delete_to_absent_s"] = round(time.monotonic() - start, 3)
    put(J / root / (t + ".sample"), row)
    say(
        root,
        t,
        "HTTP 200",
        row["create_to_http_s"],
        "deleted",
        row["delete_to_absent_s"],
    )


def pooled(fun, roots):
    with cf.ThreadPoolExecutor(max_workers=3) as pool:
        futures = [pool.submit(fun, x) for x in roots]
        for f in cf.as_completed(futures):
            f.result()


def aws_installation():
    executable = shutil.which("aws")
    directory = A.aws_install or (
        Path(executable).resolve().parent if executable else None
    )
    if directory and (A.aws_install or directory.name == "aws-cli"):
        return {
            "disk_bytes": disk(directory),
            "cache": json.loads(cmd([J / "bin/mac", "cache", directory])[0]),
        }
    return None


def compare():
    for t in ("cli", "docker", "podbag", "dedup", "aws"):
        selected = [r for r in ROOTS if not (J / r / (t + ".sample")).exists()]
        if not selected and (t == "aws" or (J / (t + ".cache")).exists()):
            continue
        if t != "aws":
            starting = J / (t + ".before.json")
            if not starting.exists():
                before, dsize = resident(t, True)
                put(starting, {"before": before, "disk_bytes": dsize})
            first = read(starting)
            before, dsize = first["before"], first["disk_bytes"]
        if t == "aws":
            install_before = aws_installation()
        pooled(lambda r, method=t: cycle(r, method), selected)
        if t == "aws" and install_before:
            put(
                J / "aws-installation.json",
                {"before": install_before, "after": aws_installation()},
            )
        if t != "aws":
            after, _ = resident(t)
            put(
                J / (t + ".cache"),
                {"before": before, "after": after, "disk_bytes": dsize},
            )


def destroy(root):
    d = J / root
    if not (d / "terraform.tfstate").exists():
        return
    state = native(root, "state", "list").splitlines()
    if not state and (d / "destroy.json").exists():
        return
    if "aws_ecs_cluster.app" in state and (d / "outputs.json").exists():
        v, o = topo(root)
        # Explicit cleanup also handles an interrupted direct AWS CLI service cycle.
        s = service_state(root)
        if s.get("status") == "ACTIVE":
            api(
                v["region"],
                "ecs",
                "delete-service",
                "--cluster",
                o["cluster"],
                "--service",
                v["name"],
                "--force",
            )
            wait_gone(root)
    begin = time.monotonic()
    out = native(root, "destroy", "-auto-approve", "-input=false", "-no-color")
    if native(root, "state", "list").strip():
        raise RuntimeError("remaining Terraform state " + root)
    m = re.search(r"Destroy complete! Resources: ([^\n]+)", out)
    put(
        d / "destroy.json",
        {"seconds": round(time.monotonic() - begin, 3), "summary": m[1]},
    )
    say(root, "destroyed", m[1])


def audit():
    # Verify per-resource names, IDs and VPC membership without publishing account IDs.
    checks = {}
    deleting_revisions = {}
    for reg in REGIONS:
        resources = {}
        filters = ["--filters", "Name=tag:BenchmarkRun,Values=" + ID]
        resources["vpcs"] = len(api(reg, "ec2", "describe-vpcs", *filters)["Vpcs"])
        resources["endpoints"] = len(
            api(reg, "ec2", "describe-vpc-endpoints", *filters)["VpcEndpoints"]
        )
        lbs = api(reg, "elbv2", "describe-load-balancers")["LoadBalancers"]
        resources["albs"] = sum(l["LoadBalancerName"].startswith(ID + "-") for l in lbs)
        resources["target_groups"] = sum(
            x["TargetGroupName"].startswith(ID + "-")
            for x in api(reg, "elbv2", "describe-target-groups")["TargetGroups"]
        )
        resources["clusters"] = sum(
            x.split("/")[-1].startswith(ID + "-")
            for x in api(reg, "ecs", "list-clusters")["clusterArns"]
        )
        resources["logs"] = len(
            api(
                reg,
                "logs",
                "describe-log-groups",
                "--log-group-name-prefix",
                "/podbag/bench/" + ID,
            )["logGroups"]
        )
        families = [
            ID + "-" + root for root, (region, _) in ROOTS.items() if region == reg
        ]
        resources["active_task_definitions"] = sum(
            len(
                api(
                    reg,
                    "ecs",
                    "list-task-definitions",
                    "--family-prefix",
                    family,
                    "--status",
                    "ACTIVE",
                )["taskDefinitionArns"]
            )
            for family in families
        )
        inactive = [
            arn
            for family in families
            for arn in api(
                reg,
                "ecs",
                "list-task-definitions",
                "--family-prefix",
                family,
                "--status",
                "INACTIVE",
            )["taskDefinitionArns"]
            if arn.rsplit("/", 1)[-1].split(":")[0] == family
        ]
        if inactive:
            deletion = api(
                reg, "ecs", "delete-task-definitions", "--task-definitions", *inactive
            )
            if deletion.get("failures"):
                raise RuntimeError("ECS task definition deletion failed")
        deleting_revisions[reg] = sum(
            len(
                api(
                    reg,
                    "ecs",
                    "list-task-definitions",
                    "--family-prefix",
                    family,
                    "--status",
                    "DELETE_IN_PROGRESS",
                )["taskDefinitionArns"]
            )
            for family in families
        )
        resources["internet_gateways"] = len(
            api(reg, "ec2", "describe-internet-gateways", *filters)["InternetGateways"]
        )
        vpcs = [
            read(J / r / "outputs.json")["vpc"]
            for r, (city, _) in ROOTS.items()
            if city == reg and (J / r / "outputs.json").exists()
        ]
        if vpcs:
            for op, key in [
                ("describe-network-interfaces", "NetworkInterfaces"),
                ("describe-subnets", "Subnets"),
                ("describe-route-tables", "RouteTables"),
                ("describe-security-groups", "SecurityGroups"),
                ("describe-network-acls", "NetworkAcls"),
            ]:
                resources[key] = len(
                    api(
                        reg,
                        "ec2",
                        op,
                        "--filters",
                        "Name=vpc-id,Values=" + ",".join(vpcs),
                    )[key]
                )
        if any(resources.values()):
            raise RuntimeError(f"Remaining resources in {reg}: {resources}")
        repositories = api(reg, "ecr", "describe-repositories")["repositories"]
        if any(x["repositoryName"] == ID for x in repositories):
            repo = read(J / (reg + ".repo"))
            tags = api(
                reg,
                "ecr",
                "list-tags-for-resource",
                "--resource-arn",
                repo["repositoryArn"],
            )["tags"]
            if {"Key": "BenchmarkRun", "Value": ID} not in tags:
                raise RuntimeError("Repository ownership check failed")
            api(reg, "ecr", "delete-repository", "--repository-name", ID, "--force")
        resources["ecr"] = sum(
            x["repositoryName"] == ID
            for x in api(reg, "ecr", "describe-repositories")["repositories"]
        )
        if resources["ecr"]:
            raise RuntimeError("Repository deletion incomplete")
        checks[reg] = resources
    roles = api(REGIONS[0], "iam", "list-roles")["Roles"]
    checks["iam_roles"] = sum(x["RoleName"].startswith(ID + "-") for x in roles)
    if checks["iam_roles"]:
        raise RuntimeError("Benchmark execution roles remain")
    put(J / "task-definition-deletions.json", deleting_revisions)
    put(J / "audit.json", checks)
    say("cleanup audit", checks)


if __name__ == "__main__":
    if A.action in ("foundation", "destroy"):
        pooled(
            foundation if A.action == "foundation" else destroy,
            [A.only] if A.only else ROOTS,
        )
    else:
        globals()[A.action]()
