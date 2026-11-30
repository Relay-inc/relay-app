//! The GCP projects and locations a vault project's Terraform points Cloud Build at, for Settings › Projects to offer
//! (src-tauri `cloudbuild_detect`). Read from the checkouts on this Mac: the `google` provider's project, every
//! `google_cloudbuild_trigger`'s project and location, `var.x` resolved from each `*.tfvars` (one environment each) and
//! the variable's default. Nothing is saved here; the settings window shows what it found and the user ticks.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

// shortcut: a line scanner, not an HCL parser. It reads `terraform fmt`'d files (one attribute per line, blocks opened
// on their header line); locals, modules, workspaces and -var flags are not followed. Upgrade to the `hcl-rs` crate when
// a repo's project comes out wrong or missing.

/// A top-level block (`provider "google"`, `resource "google_cloudbuild_trigger" "x"`, `variable "region"`) and its
/// own attributes (nested blocks are skipped).
struct Block { kind: String, labels: Vec<String>, attrs: HashMap<String, String> }

fn unquote(s: &str) -> String { s.trim().trim_matches('"').to_string() }

/// `key = value` with `key` a plain name, else None (`==`, `=>`, a nested block's header).
fn attr(line: &str) -> Option<(String, String)> {
    let (k, v) = line.split_once('=')?;
    let k = k.trim();
    if v.starts_with(['=', '>']) || k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') { return None; }
    Some((k.to_string(), v.trim().trim_end_matches('}').trim().to_string()))
}

fn blocks(text: &str) -> Vec<Block> {
    let mut out = vec![];
    let mut depth: i32 = 0;
    let mut cur: Option<Block> = None;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('#') || l.starts_with("//") { continue; }
        if depth == 0 {
            if let Some((head, rest)) = l.split_once('{') {
                let mut words = head.split_whitespace().map(unquote);
                let kind = words.next().unwrap_or_default();
                let mut b = Block { kind, labels: words.collect(), attrs: HashMap::new() };
                if let Some((k, v)) = attr(rest) { b.attrs.insert(k, v); }
                cur = Some(b);
            }
        } else if depth == 1 {
            if let (Some(b), Some((k, v))) = (cur.as_mut(), attr(l)) { b.attrs.insert(k, v); }
        }
        depth += l.matches('{').count() as i32 - l.matches('}').count() as i32;
        if depth <= 0 {
            depth = 0;
            if let Some(b) = cur.take() { out.push(b); }
        }
    }
    out
}

/// A `*.tfvars` file: its top-level `name = "value"` lines.
fn tfvars(text: &str) -> HashMap<String, String> {
    text.lines().map(str::trim).filter(|l| !l.starts_with('#') && !l.starts_with("//")).filter_map(attr)
        .filter(|(_, v)| v.starts_with('"')).map(|(k, v)| (k, unquote(&v))).collect()
}

/// A literal, or `var.x` looked up in the environment; anything else (locals, functions, interpolation) is unknown.
fn resolve(expr: &str, vars: &HashMap<String, String>) -> Option<String> {
    let e = expr.trim();
    if let Some(name) = e.strip_prefix("var.") { return vars.get(name.trim()).cloned(); }
    if e.starts_with('"') && e.ends_with('"') && e.len() > 1 && !e.contains("${") { return Some(unquote(e)); }
    None
}

/// One Terraform directory, as (file name, text) pairs: the (project, location) pairs it points Cloud Build at, each
/// with the files it came from. Every `*.tfvars` is an environment of its own; the variables' defaults are one more.
pub fn scan(files: &[(String, String)]) -> Vec<(String, String, BTreeSet<String>)> {
    let mut defaults = HashMap::new();
    let (mut provider, mut triggers) = (None::<(String, Option<String>)>, vec![]);
    for (name, text) in files.iter().filter(|(n, _)| n.ends_with(".tf")) {
        for b in blocks(text) {
            match (b.kind.as_str(), b.labels.first().map(String::as_str)) {
                ("variable", Some(v)) => { if let Some(d) = b.attrs.get("default") { defaults.insert(v.to_string(), d.clone()); } }
                ("provider", Some("google" | "google-beta")) if provider.is_none() => {
                    provider = b.attrs.get("project").map(|p| (p.clone(), b.attrs.get("region").cloned()));
                }
                ("resource", Some("google_cloudbuild_trigger")) => triggers.push((name.clone(), b.attrs.get("project").cloned(), b.attrs.get("location").cloned())),
                _ => {}
            }
        }
    }
    let defaults: HashMap<String, String> = defaults.into_iter().filter(|(_, v)| v.starts_with('"')).map(|(k, v)| (k, unquote(&v))).collect();
    let mut envs: Vec<(Option<&String>, HashMap<String, String>)> = vec![(None, defaults.clone())];
    for (name, text) in files.iter().filter(|(n, _)| n.ends_with(".tfvars")) {
        let mut vars = defaults.clone();
        vars.extend(tfvars(text));
        envs.push((Some(name), vars));
    }
    let mut out: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for (source, vars) in &envs {
        let base = provider.as_ref().and_then(|(p, _)| resolve(p, vars));
        let mut add = |project: Option<String>, location: String, file: &String| {
            let Some(project) = project.filter(|p| crate::project(p)) else { return };
            if !crate::location(&location) { return; }
            let set = out.entry((project, location)).or_default();
            set.insert(file.clone());
            if let Some(s) = source { set.insert((*s).clone()); }
        };
        // no trigger in Terraform: builds started by hand (`gcloud builds submit`) run in `global`
        if triggers.is_empty() {
            if let Some(file) = files.iter().find(|(_, t)| t.contains("provider \"google")).map(|(n, _)| n) { add(base.clone(), "global".into(), file); }
        }
        for (file, project, location) in &triggers {
            let project = project.as_deref().and_then(|p| resolve(p, vars)).or_else(|| base.clone());
            let location = location.as_deref().map_or(Some("global".to_string()), |l| resolve(l, vars));
            if let Some(l) = location { add(project, l, file); }
        }
    }
    out.into_iter().map(|((p, l), s)| (p, l, s)).collect()
}

// shortcut: 4 levels deep and 500 directories per checkout, breadth first; Terraform sits near the top of a repo
const DEPTH: usize = 4;
const DIRS: usize = 500;
const SKIP: [&str; 4] = ["node_modules", "vendor", "target", "dist"];

/// The Terraform directories under a checkout, relative to it, breadth first: a big `app/` tree must not use up the
/// budget before `infra/` next to it is seen.
fn tf_dirs(root: &Path) -> Vec<PathBuf> {
    let (mut out, mut queue, mut seen) = (vec![], VecDeque::from([(PathBuf::new(), 0)]), 0);
    while let Some((rel, depth)) = queue.pop_front() {
        if seen >= DIRS { break; }
        seen += 1;
        let Ok(entries) = fs::read_dir(root.join(&rel)) else { continue };
        let (mut has_tf, mut subs) = (false, vec![]);
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_file() && name.ends_with(".tf") { has_tf = true; }
            if ft.is_dir() && depth < DEPTH && !name.starts_with('.') && !SKIP.contains(&name.as_str()) { subs.push(rel.join(name)); }
        }
        if has_tf { out.push(rel); }
        subs.sort();
        queue.extend(subs.into_iter().map(|s| (s, depth + 1)));
    }
    out
}

/// Every checkout's Terraform: [{project, location, sources: ["<checkout>/<dir>/<file>", …]}], one per distinct
/// project and location, sorted.
pub fn detect(checkouts: &[String]) -> Value {
    let mut all: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for c in checkouts {
        let root = Path::new(c);
        let top = root.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string());
        for d in tf_dirs(root) {
            let Ok(entries) = fs::read_dir(root.join(&d)) else { continue };
            let files: Vec<(String, String)> = entries.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.ends_with(".tf") || n.ends_with(".tfvars"))
                .filter_map(|n| fs::read_to_string(root.join(&d).join(&n)).ok().map(|t| (n, t)))
                .collect();
            for (p, l, sources) in scan(&files) {
                let prefix = Path::new(&top).join(&d);
                all.entry((p, l)).or_default().extend(sources.into_iter().map(|s| prefix.join(s).to_string_lossy().to_string()));
            }
        }
    }
    Value::Array(all.into_iter().map(|((project, location), sources)| json!({ "project": project, "location": location, "sources": sources })).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn f(name: &str, text: &str) -> (String, String) { (name.into(), text.into()) }
    fn pairs(files: &[(String, String)]) -> Vec<(String, String)> { scan(files).into_iter().map(|(p, l, _)| (p, l)).collect() }

    const MAIN: &str = r#"
terraform {
  backend "gcs" {
    bucket = "orchard-tfstate"
  }
}
# provider "google" { project = "commented-out" }
provider "google" {
  project = var.project_id
  region  = var.region
}
"#;
    const VARS: &str = r#"
variable "project_id" {
  description = "GCP project ID"
  type        = string
  default     = "orchard-web"
}
variable "region" { default = "europe-west1" }
"#;
    const TRIGGERS: &str = r#"
resource "google_cloudbuild_trigger" "web" {
  name     = "deploy-web"
  location = var.region
  project  = var.project_id
  github {
    owner = "orchard"
    push {
      branch = "^main$"
    }
  }
  service_account = "projects/${var.project_id}/serviceAccounts/builder@example.com"
}
resource "google_cloudbuild_trigger" "jobs" {
  location = "us-central1"
}
"#;

    #[test]
    fn variables_and_triggers_give_each_location() {
        let files = [f("main.tf", MAIN), f("variables.tf", VARS), f("cloudbuild.tf", TRIGGERS)];
        assert_eq!(pairs(&files), [("orchard-web".into(), "europe-west1".into()), ("orchard-web".into(), "us-central1".into())]);
        assert_eq!(scan(&files)[0].2, BTreeSet::from(["cloudbuild.tf".to_string()]));
    }
    #[test]
    fn each_tfvars_is_an_environment() {
        let files = [f("main.tf", MAIN), f("variables.tf", VARS), f("cloudbuild.tf", TRIGGERS),
            f("staging.tfvars", "project_id = \"orchard-staging\"\n# region = \"asia-east1\"\n"), f("prod.tfvars", "project_id = \"orchard-prod\"\nregion = \"europe-west4\"\n")];
        let got = pairs(&files);
        for want in [("orchard-web", "europe-west1"), ("orchard-staging", "europe-west1"), ("orchard-prod", "europe-west4"), ("orchard-prod", "us-central1")] {
            assert!(got.contains(&(want.0.into(), want.1.into())), "{want:?} in {got:?}");
        }
        let prod = scan(&files).into_iter().find(|(p, l, _)| p == "orchard-prod" && l == "europe-west4").unwrap();
        assert_eq!(prod.2, BTreeSet::from(["cloudbuild.tf".to_string(), "prod.tfvars".to_string()]));
    }
    #[test]
    fn no_trigger_is_the_providers_project_in_global() {
        let files = [f("main.tf", MAIN), f("variables.tf", "variable \"project_id\" {\n  default = \"orchard-web\"\n}\n")];
        assert_eq!(pairs(&files), [("orchard-web".into(), "global".into())]);
    }
    #[test]
    fn unknown_or_invalid_values_are_left_out() {
        // no default and no tfvars: the project comes from CI, nothing to offer
        assert!(pairs(&[f("main.tf", MAIN), f("variables.tf", "variable \"project_id\" {}\n")]).is_empty());
        assert!(pairs(&[f("main.tf", "provider \"google\" {\n  project = local.project\n}\n")]).is_empty());
        assert!(pairs(&[f("main.tf", "provider \"google\" {\n  project = \"Bad Name\"\n}\n")]).is_empty());
        assert!(pairs(&[f("main.tf", "provider \"aws\" {\n  region = \"eu-west-1\"\n}\n")]).is_empty());
        assert!(pairs(&[f("x.tf", "resource \"google_cloudbuild_trigger\" \"t\" {\n  project = \"orchard-web\"\n  location = \"../x\"\n}\n")]).is_empty());
    }
    #[test]
    fn checkouts_are_walked_and_merged() {
        let root = std::env::temp_dir().join(format!("relay-cbdetect-{}", std::process::id()));
        let a = root.join("orchard");
        let _ = fs::remove_dir_all(&root);
        for d in ["infra", "infra-copy", "node_modules/x", ".terraform/modules"] { fs::create_dir_all(a.join(d)).unwrap(); }
        // more folders under `app/` than the budget, sorted before `infra/`: breadth first still reaches it
        for i in 0..DIRS { fs::create_dir_all(a.join(format!("app/m{i:03}/src"))).unwrap(); }
        for d in ["infra", "infra-copy"] {
            fs::write(a.join(d).join("main.tf"), MAIN).unwrap();
            fs::write(a.join(d).join("variables.tf"), VARS).unwrap();
        }
        fs::write(a.join("node_modules/x/main.tf"), "provider \"google\" {\n  project = \"nope-project\"\n}\n").unwrap();
        fs::write(a.join(".terraform/modules/main.tf"), "provider \"google\" {\n  project = \"nope-project\"\n}\n").unwrap();
        let v = detect(&[a.to_string_lossy().to_string(), root.join("missing").to_string_lossy().to_string()]);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(v.as_array().unwrap().len(), 1, "{v}");
        assert_eq!(v[0]["project"], "orchard-web");
        assert_eq!(v[0]["location"], "global");
        assert_eq!(v[0]["sources"], json!(["orchard/infra-copy/main.tf", "orchard/infra/main.tf"]));
    }
}
