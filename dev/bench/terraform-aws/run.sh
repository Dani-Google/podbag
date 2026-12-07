#!/bin/sh
# Run Terraform in one root using an existing S3 backend and short-lived credentials.
set -eu
root=${1:?usage: run.sh dev/seoul|prod/seoul|prod/tokyo COMMAND [ARGS]}
shift
case "$root" in dev/seoul|prod/seoul|prod/tokyo) ;; *) exit 2 ;; esac
: "${1:?supply a Terraform command}" "${TF_MIRROR_VOLUME:?}" "${TF_VAR_account_id:?}" "${AWS_SHARED_CREDENTIALS_FILE:?}"
case "$TF_MIRROR_VOLUME" in .*|-*|*[!A-Za-z0-9_.-]*) exit 2 ;; esac
case "$TF_VAR_account_id" in *[!0-9]*|'') exit 2 ;; esac
test "${#TF_VAR_account_id}" -eq 12
test -f "$AWS_SHARED_CREDENTIALS_FILE"
lab=$(cd "$(dirname "$0")" && pwd -P)
if test "$1" = init; then
  shift
  set -- init -lockfile=readonly \
    "-backend-config=bucket=${STATE_BUCKET:?}" "-backend-config=region=${STATE_REGION:?}" \
    "-backend-config=kms_key_id=${STATE_KMS_KEY_ARN:?}" \
    "-backend-config=allowed_account_ids=[\"$TF_VAR_account_id\"]" "$@"
fi
exec podbag run --rm -i -w "/lab/environments/$root" \
  -v "$lab/environments/$root:/lab/environments/$root" -v "$lab/modules:/lab/modules:ro" \
  -v "$TF_MIRROR_VOLUME:/store:ro" -v "$AWS_SHARED_CREDENTIALS_FILE:/run/aws-session:ro" \
  -e "TF_VAR_account_id=$TF_VAR_account_id" -e "PROJECT=$(echo "$root" | tr / -)" \
  -e AWS_SHARED_CREDENTIALS_FILE=/run/aws-session -e "AWS_PROFILE=${AWS_PROFILE:-default}" \
  -e AWS_EC2_METADATA_DISABLED=true -e CHECKPOINT_DISABLE=1 \
  --entrypoint /bin/sh docker.io/hashicorp/terraform:1.10.0 -ec '
    export TF_CLI_CONFIG_FILE=/tmp/terraform.tfrc
    printf "provider_installation {\n filesystem_mirror {\n path = \"/store/mirrors/%s\"\n }\n}\n" "$PROJECT" > "$TF_CLI_CONFIG_FILE"
    exec terraform "$@"
  ' terraform "$@"
