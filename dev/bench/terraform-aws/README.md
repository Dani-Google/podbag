# Independent AWS provider mirrors

Three Terraform roots use the same Linux AWS provider from the official Terraform image. Each root has its own mirror directory. A trusted publisher stores identical package files once on a named volume. Readers mount the volume read-only. The mirror names organize installations; use separate volumes for tenants with different trust or confidentiality requirements.

## AWS footprint

| Root | Region | VPC CIDR |
| --- | --- | --- |
| dev/seoul | ap-northeast-2 | 10.10.0.0/16 |
| prod/seoul | ap-northeast-2 | 10.20.0.0/16 |
| prod/tokyo | ap-northeast-1 | 10.30.0.0/16 |

Each root creates one VPC and one application security group with empty ingress and egress rules. AWS creates a default security group, network ACL and main route table with each VPC. Each root has a distinct remote state key. The dev and prod roots can run with different account IDs and roles.

## Verify without an AWS account

From this directory, start PODBAG and run the following commands. The seed downloads the signed package for the image platform using the committed lock file. Repeating the seed is safe. The test container has no external network.

```sh
export TF_MIRROR_VOLUME=tf-aws-example
./prepare.sh "$TF_MIRROR_VOLUME"
podbag run --rm --network none -v "$PWD:/lab:ro" -v "$TF_MIRROR_VOLUME:/store:ro" \
  --entrypoint /bin/sh docker.io/hashicorp/terraform:1.10.0 /lab/tests/offline.sh
```

The image and AWS provider versions reproduce the measurements. To upgrade, update the image references and provider constraints together, regenerate both Linux platform checksums with `terraform providers lock`, and copy the reviewed lock file to all three roots.

## Deploy one root

Use a short-lived role session for the target account. Set `AWS_SHARED_CREDENTIALS_FILE` to a dedicated credentials file containing that session. Set `AWS_PROFILE` if the profile is named. Set `TF_VAR_account_id` to the approved account independently of the active credentials. Both the backend and provider check the account during initialization or use.

Supply an existing private, versioned S3 state bucket and a customer-managed KMS key. Set `STATE_BUCKET`, `STATE_REGION` and `STATE_KMS_KEY_ARN`. Enable S3 Block Public Access and restrict transport to TLS. Scope the role to its state object and its adjacent `.tflock` object, the KMS key and the EC2 VPC/security-group operations for its region. Allow deletion of its lock object. Keep dev and prod state access separate. This example expects the backend and workload role to use the same account.

```sh
./run.sh dev/seoul init
./run.sh dev/seoul plan -out=create.tfplan
./run.sh dev/seoul apply create.tfplan
./run.sh dev/seoul plan -destroy -out=delete.tfplan
./run.sh dev/seoul apply delete.tfplan
./run.sh dev/seoul state list
```

Check the plan before each apply. An empty final listing means that root manages no resources. Use the corresponding root and role for production. Keep the S3 backend and its state history after workload destruction. Remove the dedicated mirror volume with `podbag volume rm "$TF_MIRROR_VOLUME"` when all consumers have finished.

[Terraform on AWS security guidance](https://docs.aws.amazon.com/prescriptive-guidance/latest/terraform-aws-provider-best-practices/security.html) · [S3 backend permissions and locking](https://developer.hashicorp.com/terraform/language/backend/s3) · [Terraform provider installation](https://developer.hashicorp.com/terraform/cli/config/config-file#provider-installation)

## Measurements

The data in [measurements.json](measurements.json) comes from two experiments. The live experiment used local state and three real VPC/security-group pairs per method. It verified create and delete in Seoul and Tokyo. The S3 backend above is the team deployment configuration; its latency was outside that experiment.

The resource experiment used three local roots, empty state, real provider binaries, and offline plans. For Linux, evict only the test mirror files before measuring. Initialize the roots in sequence. Count disk blocks once per inode. Query resident file pages with `mincore` once per inode after each root. The [measurement probe](tests/probe.c) samples combined Terraform/provider RSS approximately every 10 ms. The JSON includes observations for each root. RSS and resident file pages can overlap. The AWS CLI used read-only VPC queries for its memory measurement. The macOS mirror was already resident after file copying.

| Three Linux mirrors | Disk (MiB) | Resident provider pages (MiB) | Median peak plan RSS (MiB) |
| --- | ---: | ---: | ---: |
| Docker, copies | 985.77 | 985.69 | 401.11 |
| PODBAG, copies | 985.77 | 985.69 | 434.85 |
| PODBAG, linked files | 328.64 | 328.56 | 432.81 |

The observed saving applies to independent mirrors containing identical package files. A common Terraform filesystem mirror can also share one provider copy. Docker volumes on a suitable filesystem can implement the same hard-link design.
