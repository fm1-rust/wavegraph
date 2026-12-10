#!/usr/bin/env bash
set -euo pipefail

# Read the attempt's jobs as a stream of JSON objects. Print the job ID only
# when GitHub confirms that it could not allocate the requested hosted runner.
job_id=$(jq -sr --arg label "$1" '
  map(select(.status == "completed" and (.conclusion == "failure" or .conclusion == "cancelled")
    and (.labels | index($label) != null) and (.runner_id // 0) == 0
    and (.runner_name // "") == "" and .steps == [])) |
  select(length == 1) | .[0].id | numbers')
[[ -n "$job_id" ]] || exit 0

# A manual cancellation can also leave a job with no runner and no steps.
gh api --paginate "repos/$GH_REPO/check-runs/$job_id/annotations?per_page=100" |
  jq -sr --arg id "$job_id" '
    [.[][] | select(.annotation_level == "failure") | .message] |
    select(length > 0 and all(.[]; startswith("The job was not acquired by Runner of type hosted"))) |
    $id'
