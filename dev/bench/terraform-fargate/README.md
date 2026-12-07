# Terraform provider mirrors on a live Fargate workload

Three independent Terraform roots deploy the same service in development Seoul, production Seoul and production Tokyo. Each root has its own state, working directory, VPC, ALB, target group, ECS cluster and log group. The two roots in Seoul share a regional ECR repository. All tasks pull the same immutable ARM64 manifest by digest. Each root spans two Availability Zones.

## Workload

A public HTTP listener on port 8080 accepts only the test client’s IPv4 address. The IP target group forwards port 8080 to two private Fargate tasks. Each task requests 0.25 vCPU and 512 MiB. The non-root HTTP server has a read-only root filesystem. The ECR API, ECR registry and CloudWatch Logs use interface endpoints. ECR image layers use an S3 gateway endpoint. The task execution role can read the benchmark repository and write its application logs.

The benchmark holds the network, ALB and task definition constant between service cycles. AWS CLI sends ECS API calls directly. Terraform CLI, Docker, PODBAG and PODBAG with hard-linked mirrors each plan, deploy and remove one equivalent ECS service. The service-only plan uses the just-created local foundation state with `-refresh=false`. Final teardown uses a full refresh. Each service cycle checks the image digest of both tasks, two healthy ALB targets with an exact HTTP 200 matcher, and a successful loopback request with the expected body on each task. Each task logs its own numeric counters once at startup. The driver reads the streams for the two current task IDs. External client requests were exercised in the pilot only. It waits for deregistration before starting the next method.

## Files under test

The Linux runners use the same official `hashicorp/terraform:1.10.0` image. Each engine seeds its mirrors with a verified `terraform init` against the checked-in dependency lock. The publisher hashes regular files and hard-links the matching bytes and mode on one volume. Each root mounts the store read-only and uses its own unpacked `filesystem_mirror` path. The consumer init has no direct registry fallback. Docker and ordinary PODBAG use physical copies on separate engines. The storage-only Docker control runs the same publisher on a fresh volume, performs three offline initializations and measures disk blocks and file residency. It removes the control volume on exit.

The offline check initializes each project with networking disabled. It also counts distinct provider inodes. After the mirrors step, run this against the read-only store. Use the run ID printed by the ECR bootstrap or the formula in the cleanup section.

```sh
podbag run --rm --network none -v "$run_id-podbag:/store:ro" \
  -v "$job/versions:/input:ro" -v "$PWD/tools:/tools:ro" \
  --entrypoint /bin/sh docker.io/hashicorp/terraform:1.10.0 /tools/offline.sh dedup
```

## Reproduce on an Apple Silicon Mac

Use a dedicated AWS test account or profile with permissions for the resources in `infra/main.tf`, ECR and ECS. The ALBs, interface endpoints, Fargate tasks, public IPv4 addresses and logs incur charges. Start the existing PODBAG VM and a dedicated Linux ARM64 Docker context. The measured VMs used 5 vCPUs and 6 GiB each. Install Terraform 1.10.0, AWS CLI v2, Python 3, Clang and Zig. Keep the private job directory on a path shared with both engines. Select the actual public IPv4 address used by the HTTP client if it has a different egress address from HTTPS.

```sh
cd dev/bench/terraform-fargate
job=$(mktemp -d "$PWD/.fargate.XXXXXX")
context=colima-fargate-bench
aws sts get-caller-identity
./prepare.sh "$job" "$context"
python3 run.py bootstrap "$job" --context "$context" --client-ip "$HTTP_CLIENT_IP"
python3 run.py mirrors "$job" --context "$context"
./tools/docker-control.sh "$job" "$context"
python3 run.py foundation "$job" --context "$context"
python3 run.py compare "$job" --context "$context"
```

## Clean up and export

Run teardown even if the benchmark stops early. Keep the private job directory until the audit has succeeded. The audit checks VPC IDs, interfaces, endpoints, subnets, route tables, security groups, network ACLs, internet gateways, ALBs, target groups, ECS clusters, active task definitions, log groups and execution roles. It deletes the run-tagged ECR repositories and requests permanent deletion of inactive task definitions. ECS may retain task history and definition deletion records temporarily.

```sh
python3 run.py destroy "$job" --context "$context"
python3 run.py audit "$job" --context "$context"
python3 report.py "$job" --export measurements.json
run_id=$(python3 -c 'import hashlib,pathlib,sys; print("pbfg-"+hashlib.sha256(pathlib.Path(sys.argv[1]).name.encode()).hexdigest()[:8])' "$job")
docker --context "$context" volume rm "$run_id-docker"
podbag volume rm "$run_id-podbag"
```

Dispose of the private job directory and the dedicated Docker VM after recording the results. Remove only images and local resources that the run introduced. Use `python3 report.py measurements.json` to read the published results offline.

## Reading the results

- Disk is allocated mirror blocks from `du -sk`, including store metadata. Linux reports blocks on the guest volume filesystem. The Docker or PODBAG VM disk image, image store, project state, plans and build caches are outside that number. Page cache is measured with `mincore` once per device and inode. Linux requests eviction of only the benchmark files before each trial. macOS records its existing cache state. One MiB is 1,048,576 bytes.
- The recorded Linux versions were 6.8.0-117-generic (Docker) and 6.18.64-podbag (PODBAG). Both reported five CPUs. Linux reported 6,053,068 KiB and 6,141,428 KiB of usable memory respectively. The host used AWS CLI 2.32.1, Docker CLI 29.10.1 and PODBAG 0.5.2.
- The probe samples the command and descendants about every 10 ms. RSS is the peak sum of resident process sizes. Shared resident pages can appear more than once. The table reports the median peak for three plans, or three ECS lookups for AWS CLI. Engine or VM memory is outside this counter.
- Readiness covers service creation through both ALB target health checks and receipt of the two current application log records. Deletion includes waiting for an inactive service and an empty target group. The three roots run concurrently for each method. The raw file retains each observation. One cycle per method and root cannot establish a speed ranking.
- The app samples PID 1 RSS, cgroup memory, cgroup file cache and used filesystem blocks through a loopback request on each task, yielding 30 point samples in 15 cycles. The filesystem includes runtime data. ECR compressed image bytes and task memory reservations are separate measurements.

[AWS Fargate networking](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/fargate-task-networking.html) · [ECR VPC endpoints](https://docs.aws.amazon.com/AmazonECR/latest/userguide/vpc-endpoints.html) · [Terraform provider installation](https://developer.hashicorp.com/terraform/cli/config/config-file#provider-installation)
