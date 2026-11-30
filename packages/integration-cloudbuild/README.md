# integration-cloudbuild

Google Cloud Build, read-only. Not a board: it has no webview package, the main window's side is
`src/application/cloudbuild` and the settings' side `src/application/settings/cloudbuild.ts`. A vault project linked to
one or more GCP projects (settings.json `cloudbuild.<vault project>` = `[{ project, location }, …]`, location `global`
by default; a single object from before still reads) gets a
button in its title bar: its dot is the worst status of the project's triggers (failed, then running, then passed), its
menu lists each trigger with its last build (branch, commit, when), and a click opens the build's log in the Google
Cloud console. Builds that came from no trigger are grouped as "Manual". Refreshed when the title bar shows and when
the menu opens, at most once a minute. One call per linked project and location, side by side: the last 50 builds there, so a trigger that has not run among
those is not listed. With several links each trigger shows its project and location.

## Setup

1. Install the Google Cloud CLI and run `gcloud auth login`.
2. The account needs `cloudbuild.builds.list` on the project (role Cloud Build Viewer).
3. In Vault › Settings… › Integrations › Cloud Build, Connect, then Check (lists the projects the login can see).
4. Per vault project, in Settings › Projects, add its GCP projects and locations, or Link what Found in Terraform offers.

## Found in Terraform (`src/detect.rs`)

Settings › Projects reads the project's checkouts on this Mac (the same ones its pipeline uses, with those picked by
hand), up to 4 levels deep, skipping dot folders, `node_modules`, `vendor`, `target` and `dist`. Per Terraform directory:
the `google` (or `google-beta`) provider's `project`, and per `google_cloudbuild_trigger` its `project` and `location`
(`global` when absent; no trigger at all gives the provider's project in `global`). `var.x` resolves from each
`*.tfvars` (one environment each) and from the variable's `default`. Locals, modules and `-var` flags are not followed,
and it is a line scanner, so it expects `terraform fmt`'d files. Only GCP projects the gcloud login sees are offered;
nothing is linked until the user clicks Link.

No token is stored. The backend runs `gcloud auth print-access-token` (gcloud found on the login-shell PATH, as gh is),
keeps the token in memory for 45 minutes (a re-check in the settings drops it), and sends it to curl on stdin as
`Authorization: Bearer`. It never reaches the webview.

## What the backend allows

Only `GET`, without a body, on:

- `cloudresourcemanager.googleapis.com/v1/projects` (the project picker), with at most `pageSize` and `pageToken`
- `cloudbuild.googleapis.com/v1/projects/<project>/locations/<location>/builds`, with at most `pageSize`

`<project>` is a GCP project id, `<location>` is `global` or a region like `europe-west1`. Anything else, including
starting, retrying or cancelling a build, is refused before it leaves the app, so an account with more rights than
needed still cannot change anything through Relay.

## Agent actions (`relay cloudbuild.builds`)

Read-only, `auto`, listed in `relay help` while Cloud Build is on. It goes through the allowlist above, with gcloud's
login as the Builds tab does, and never prints the token.

`relay cloudbuild.builds project=<vault project>` (the Google Cloud project linked in Settings › Projects; with several,
add `gcp_project=` and, when that one has several locations, `location=`) gives the
Builds tab's data: the newest build of each trigger among the project's last 50 builds, newest first: `trigger`,
`status` (Cloud Build's own), `branch`, `commit`, `started`, `finished` and the `log` link (console links only).
