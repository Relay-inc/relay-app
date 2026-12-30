// The command line of relay-server, shared by its own binary (main.rs) and the Relay app (`relay --relay-server …`).

use crate::{clients, data_dir, pair_line, revoke, set_broker_env, Server};
use std::process::exit;

const USAGE: &str = "relay-server: runs Relay conversations on this machine

  relay-server serve [--port 47800] [--bind 0.0.0.0] [--ram-disk [--ram-disk-size <GiB>]]
                                                        run (a launchd or systemd service, a scheduled task on
                                                        Windows, see `service`)
  relay-server pair [--host <ip>] [--port <port>]      a one-time line to paste in Relay › Settings › Machines
  relay-server team <email> [--host <host>] [--port <port>] [--name <name>]
                                                        make this a team server (once, on an empty data folder)
                                                        with <email> an organisation admin, and print an invite
                                                        link for one of its devices (again: a new link). --name
                                                        names the organisation, as Relay shows it
  relay-server slack set|status|unset                  the team's shared Slack bot (a team server): set asks for
                                                        its app-level (xapp-) and bot (xoxb-) tokens on stdin
  relay-server slack manifest [--name <name>]          the bot's Slack app manifest, for api.slack.com/apps ›
                                                        Create New App › From an app manifest
  relay-server clients                                  the paired devices
  relay-server revoke <name | fingerprint>              unpair a device, at once (and take it out of its shared vaults)
  relay-server vaults                                   the shared vaults: members and open invites
  relay-server service                                  a service file that keeps `serve` running
  relay-server info                                     this server's fingerprint and data folder
  relay-server version                                  this binary's version (Relay's)
  relay-server diagnostics                              what the server's memory did, and for which work
  relay-server health                                   whether `serve` answers here (a container's healthcheck)
  relay-server git-credential <token file> <get|store|erase>
                                                        git's credential helper for github.com, set by the server

The data folder is RELAY_SERVER_DATA, else the platform's application data folder. --ram-disk (Mac) keeps the
mirror's working copy on a RAM disk, as a tmpfs does on Linux, 4 GiB unless --ram-disk-size says 1 to 64 (RAM is only
used as it fills). Windows has neither: the working copy is on disk there,
in a folder only this user may open.";

fn flag(args: &[String], name: &str) -> Option<String> { args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned() }
fn fail(e: impl std::fmt::Display) -> ! { eprintln!("relay-server: {e}"); exit(1) }

/// The commands after the program's name, `a[0]`: `relay-server <command>`, or `relay --relay-server <command>` when
/// the Relay app runs as the server (its LaunchAgent). Whoever calls this answers `--broker`.
pub fn run(a: &[String]) {
    let data = data_dir();
    if crate::upgrade::follows(a.get(1).map(String::as_str)) { crate::upgrade::adopt(&data); }
    match a.get(1).map(String::as_str) {
        Some("serve") => {
            #[cfg(windows)]
            let _lock = windows_serve(&data);
            // before Server::new starts any thread, see ramdisk::eject_on_stop
            if a.iter().any(|x| x == "--ram-disk") { ram_disk(&data, a); }
            set_broker_env();
            let port: u16 = flag(a, "--port").map(|p| p.parse().unwrap_or_else(|_| fail("bad --port"))).unwrap_or(relay_remote::proto::PORT);
            let bind = flag(a, "--bind").unwrap_or_else(|| "0.0.0.0".into());
            let server = Server::new(&data).unwrap_or_else(|e| fail(format!("{}: {e}", data.display())));
            let listener = std::net::TcpListener::bind((bind.as_str(), port)).unwrap_or_else(|e| fail(format!("{bind}:{port}: {e}")));
            eprintln!("relay-server: listening on {bind}:{port}, fingerprint {}, {} paired device(s)", server.fingerprint(), clients(&data).len());
            server.run(listener).unwrap_or_else(|e| fail(e));
        }
        Some("pair") => {
            let port = flag(a, "--port").map(|p| p.parse().unwrap_or_else(|_| fail("bad --port")));
            let line = pair_line(&data, flag(a, "--host"), port).unwrap_or_else(|e| fail(e));
            println!("Paste this line in Relay › Settings › Machines. It works once, for 10 minutes:\n\n{line}\n");
        }
        Some("team") => {
            let email = a.get(2).filter(|e| !e.starts_with("--")).unwrap_or_else(|| fail("team <email> [--host <host>] [--port <port>] [--name <name>]"));
            let inv = crate::team::init(&data, email, flag(a, "--name").as_deref()).unwrap_or_else(|e| fail(e));
            let link = crate::team_link(&data, flag(a, "--host"), flag(a, "--port").map(|p| p.parse().unwrap_or_else(|_| fail("bad --port"))), &inv).unwrap_or_else(|e| fail(e));
            println!("This is a team server. Open this link in Relay on a device of {} (the workspace menu › Add a server…, Join). It works once, for 7 days:\n\n{link}\n", inv["email"].as_str().unwrap_or(email));
        }
        Some("slack") => match a.get(2).map(String::as_str) {
            Some("set") => {
                // on stdin, never as arguments: those show in `ps` and the shell's history
                let line = |what: &str| { eprint!("{what}: "); let mut l = String::new(); std::io::stdin().read_line(&mut l).ok(); l };
                let (app, bot) = (line("App-level token (xapp-…)"), line("Bot token (xoxb-…)"));
                let t = crate::slack::set(&data, &app, &bot).unwrap_or_else(|e| fail(e));
                println!("The Slack bot is set for {}. A running server connects within seconds.", t.team);
            }
            Some("status") => match crate::slack::tokens(&data) {
                None => println!("No Slack bot set."),
                Some(t) => {
                    let s = crate::slack::status(&data);
                    println!("Slack bot of {} (bot user {}): {}{}", t.team, t.bot_user, s["state"].as_str().unwrap_or("not started (is serve running?)"),
                        s["reason"].as_str().map(|r| format!(", {r}")).unwrap_or_default());
                }
            },
            Some("manifest") => println!("{}", serde_json::to_string_pretty(&relay_slack::team_manifest(&flag(a, "--name").unwrap_or_default())).unwrap()),
            Some("unset") => { crate::slack::unset(&data).unwrap_or_else(|e| fail(e)); println!("The Slack bot is unset. A running server disconnects within seconds."); }
            _ => fail("slack set|status|unset|manifest [--name <name>]"),
        },
        Some("clients") => {
            let list = clients(&data);
            if list.is_empty() { println!("No paired devices."); }
            for c in &list {
                let of = c.parent.as_ref().map(|p| format!("  linked to {}", list.iter().find(|x| &x.fp == p).map_or("?", |x| x.name.as_str()))).unwrap_or_default();
                println!("{}  {}…  paired {}{of}", c.name, &c.fp[..16], c.added);
            }
        }
        Some("revoke") => {
            let who = a.get(2).unwrap_or_else(|| fail("revoke <name | fingerprint>"));
            let gone = revoke(&data, who).unwrap_or_else(|e| fail(e));
            if gone.is_empty() { fail(format!("no paired device {who:?}")); }
            for c in gone { println!("Revoked {} ({}…). New connections from it fail.", c.name, &c.fp[..16]); }
        }
        Some("vaults") => {
            let all = crate::vaults::all(&data);
            if all.is_empty() { println!("No shared vaults."); }
            for v in &all {
                println!("{}  {}  {} member(s), {} open invite(s)", v.name, v.id, v.members.len(), v.invites.len());
                for m in &v.members { println!("  {}  {}  {}…", m.name, m.role, &m.fp[..16]); }
            }
        }
        Some("info") => {
            let id = crate::identity(&data).unwrap_or_else(|e| fail(e));
            println!("fingerprint {}\ndata {}", id.fingerprint(), data.display());
        }
        Some("diagnostics") => print!("{}", crate::diag::report(&data)),
        Some("version") => println!("{}", crate::upgrade::VERSION),
        Some("health") => {
            // a TLS handshake with this server's own certificate on the port `serve` wrote, and one request
            let id = crate::identity(&data).unwrap_or_else(|e| fail(e));
            let port = std::fs::read_to_string(data.join("serve.json")).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .and_then(|v| v["port"].as_u64()).unwrap_or_else(|| fail("not serving (no serve.json)"));
            let fp = id.fingerprint();
            let v = relay_remote::client::Client::new("127.0.0.1", port as u16, &fp, id).call(serde_json::json!({"op": "health"})).unwrap_or_else(|e| fail(e));
            println!("ok {} on port {port}", v["version"].as_str().unwrap_or("?"));
        }
        Some("git-credential") => {
            let (Some(file), Some(op)) = (a.get(2), a.get(3)) else { fail("git-credential <token file> <get|store|erase>") };
            let mut input = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut input).ok();
            print!("{}", crate::github::credential(std::path::Path::new(file), op, &input));
        }
        Some("service") => print!("{}", crate::service_file()),
        _ => { println!("{USAGE}"); }
    }
}

/// `serve --ram-disk`: the working copy (`<data>/work`) on a RAM disk, ejected when the server stops. A Mac only, and
/// not when RELAY_SERVER_WORKDIR points elsewhere. Without one the server runs on, and Mirror warns about the disk.
#[cfg(target_os = "macos")]
fn ram_disk(data: &std::path::Path, a: &[String]) {
    let gib = flag(a, "--ram-disk-size").map_or(crate::ramdisk::DEFAULT_GIB, |g| g.parse().ok().filter(|g| crate::ramdisk::GIB_RANGE.contains(g))
        .unwrap_or_else(|| fail("bad --ram-disk-size: a whole number of GiB, 1 to 64")));
    if std::env::var_os("RELAY_SERVER_WORKDIR").is_some() { return; }
    match crate::ramdisk::mount(&data.join("work"), gib) {
        Ok(dev) => crate::ramdisk::eject_on_stop(dev),
        Err(e) => eprintln!("relay-server: {e}"),
    }
}
#[cfg(not(target_os = "macos"))]
fn ram_disk(_: &std::path::Path, _: &[String]) { eprintln!("relay-server: --ram-disk is for a Mac, mount a tmpfs here (RELAY_SERVER_WORKDIR)"); }

/// Windows, before `serve` starts: the data folder's lock (one server at a time, also across an update, upgrade::lock)
/// and the data folder and working copy for this user only. Without a RAM disk the working copy's plaintext is on
/// disk, so that DACL is the wall: no serving without it.
// ponytail: the working copy on disk behind a user-only DACL, a RAM disk driver if plaintext may not touch the disk
#[cfg(windows)]
fn windows_serve(data: &std::path::Path) -> std::fs::File {
    let lock = crate::upgrade::lock(data).unwrap_or_else(|e| fail(e));
    for d in [data.to_path_buf(), crate::mirror::work_dir(data)] { crate::private_dir(&d).unwrap_or_else(|e| fail(format!("{}: {e}", d.display()))); }
    lock
}
