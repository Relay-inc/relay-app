// Relay: a shell around real coding-agent CLIs (Claude Code, and more behind the agent-provider contract in
// packages/agent-core). Every conversation is a process of its provider, in the vault, on the user's own
// login (no API key). Permission requests and questions come in as files in the pending folder. Mail tools
// (mail/) are answered by the app itself over Claude Code's stdin/stdout pipe, as the in-process MCP server
// `relay-mail`; the other providers do not get mail.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_deep_link::DeepLinkExt;
use agent_core::{pending, usage, AgentProvider, Fence, Job, JobTools, Terminal};

mod actions;
mod util;
mod agents;
mod watch;
mod anywhere;
mod touches;
mod awake;
pub use relay_remote::broker;
mod calendar;
mod windows_zones;
mod comments;
mod design;
mod commits;
mod dictation;
mod files;
mod platform;
#[cfg(target_os = "macos")]
mod host;
// this PC as a work machine: relay-server under Task Scheduler
#[cfg(windows)]
#[path = "host_windows.rs"]
mod host;
// relay-server runs on Linux on its own (Docker), the app is not its host there
#[cfg(not(any(target_os = "macos", windows)))]
mod host {
    pub fn status() -> serde_json::Value { serde_json::json!({"supported": false, "on": false, "running": false, "ram": false, "fingerprint": "", "clients": []}) }
    pub fn set(_on: bool) -> Result<serde_json::Value, String> { Err("A work machine needs macOS or Windows.".into()) }
    pub fn pair() -> Result<String, String> { Err("A work machine needs macOS or Windows.".into()) }
    pub fn refresh() {}
    pub fn work_dir() -> Option<std::path::PathBuf> { None }
}
mod machine_git;
mod machines;
mod mirror;
mod favicon;
mod git;
mod explorer;
mod mail;
mod meeting;
mod phone_recording;
mod migrate;
mod attach;
mod automations;
mod artifact;
pub mod screenshot;
mod changes;
mod pagefiles;
mod homes;
mod types;
mod projects;
mod tidy;
mod templates;
mod vaultcheck;
pub mod notify;
mod permissions;
mod orch;
mod plugins;
mod providers;
mod gcloud;
mod aikido;
mod notion;
mod pty;
mod chatsearch;
mod related;
mod relay_config;
mod reminders;
mod retry;
mod inbox;
mod scratch;
mod secrets;
mod session;
mod policy;
mod share;
mod shared_vaults;
mod slack;
mod mentions;
mod sso;
mod team;
pub(crate) use policy::{all_vaults, extra_vaults, fence_in, in_shared_vault, own_extra, project_home, SHARED_NO_READ};
#[cfg(feature = "selftest")]
mod selftest;
mod snapshot;
mod updater;
mod tray;
mod vault;
mod windows;
mod uilog;
mod uistate;
mod vaultsync;
mod worktrees;

use session::{account_of, limit_key, pipe_reply, quit, reattach, reattach_remote, spawn_or_get, Proc};

fn home() -> String { agent_core::home() }
/// The vault folder from the settings, "" before one is chosen.
fn vault(st: &App) -> String {
    st.settings.lock().unwrap()["vault"].as_str().unwrap_or("").to_string()
}
/// The vault's mapping: the paths in its .relay/config.json; for a vault without one, the mapping an older
/// version stored in settings.json, or what detection finds. set_settings writes it to the config.
fn vault_map(s: &Value, v: &str) -> Value {
    if v.is_empty() { return vault::merge(&json!({}), &json!({})); }
    if let Some(p) = relay_config::load(v).map(|c| c["paths"].clone()).filter(Value::is_object) { return vault::merge(&json!({}), &p); }
    let stored = &s["vaults"][v];
    if stored.is_object() { vault::merge(&json!({}), stored) } else { vault::merge(&vault::detect(v).1, stored) }
}
/// The configured vault with its mapping and which mapped paths exist.
fn vault_of(s: &Value) -> Value {
    let v = s["vault"].as_str().unwrap_or("");
    vault::status(v, &vault_map(s, v))
}
/// The vault, or an error when none is set up yet: nothing runs or reads outside a chosen vault.
pub(crate) fn need_vault(st: &App) -> Result<String, String> {
    let s = st.settings.lock().unwrap();
    let vs = vault_of(&s);
    if vs["ok"] == true { Ok(vs["vault"].as_str().unwrap().to_string()) } else { Err(tr(ui_lang_of(&s), "err.no_vault_set")) }
}
/// The reminders file (it may not exist yet), the action log and the UI language. Needs a usable vault.
fn rem_ctx(app: &AppHandle) -> Result<(PathBuf, PathBuf, &'static str), String> {
    let (st, lang) = { let s = app.state::<App>().settings.lock().unwrap().clone(); (vault_of(&s), ui_lang_of(&s)) };
    if st["ok"] != true { return Err(tr(lang, "err.no_vault_set")); }
    let file = vault::resolve(st["vault"].as_str().unwrap(), st["map"]["reminders"].as_str().unwrap_or(vault::REMINDERS));
    Ok((file, data_dir(app).join("reminder-actions.log"), lang))
}
/// An engine error in the UI language: its err.* keys translated, anything else (I/O) as is.
fn rem_err(lang: &str, e: String) -> String { if e.starts_with("err.") { tr(lang, &e) } else { e } }
use relay_orch::{brain, gh_repo};
/// Settings as stored on disk, with the defaults filled in for missing or malformed keys.
fn norm(mut v: Value) -> Value {
    if !v.is_object() { v = json!({}); }
    if !v["vault"].is_string() { v["vault"] = json!(""); }
    for k in ["projects", "overrides", "vaults", "github", "mail"] { if !v[k].is_object() { v[k] = json!({}); } }
    for k in ["extraVaults", "sharedVaults"] { if !v[k].is_array() { v[k] = json!([]); } }
    providers::migrate(&mut v); // integrations.<provider> and boards, from the old top-level "productive" too
    agents::migrate(&mut v);    // agents.default and agents.providers.<id>: on, bin
    plugins::norm(&mut v);      // plugins: the MCP servers (plugins.rs), checked in set_settings
    calendar::norm(&mut v);     // calendar.on and calendar.feeds[].email, the addresses are in the keychain
    slack::norm(&mut v);        // slackChannels and slackTrusted (Settings › Mentions), the tokens are in the keychain
    mentions::norm(&mut v);     // githubMentions and linearMentions (Settings › Mentions): on, trusted usernames
    if !v["github"]["on"].is_boolean() { v["github"]["on"] = json!(false); }
    if !v["github"]["owners"].is_string() { v["github"]["owners"] = json!(""); }
    if !v["mail"]["on"].is_boolean() { v["mail"]["on"] = json!(false); }
    if !v["mail"]["account"].is_string() { v["mail"]["account"] = json!(""); }
    if !v["mail"]["accounts"].is_array() { v["mail"]["accounts"] = json!([]); }
    if !v["mail"]["experimental"].is_boolean() { v["mail"]["experimental"] = json!(false); }
    // Files (pages, editing, team documents) is experimental and off until switched on in Settings › General
    if !v["experimental"].is_object() { v["experimental"] = json!({}); }
    if !v["experimental"]["files"].is_boolean() { v["experimental"]["files"] = json!(false); }
    // Mentions (Slack, beta) is off until switched on in Settings › Labs: off, the Slack client does not run
    if !v["experimental"]["mentions"].is_boolean() { v["experimental"]["mentions"] = json!(false); }
    // Automations (beta) likewise: off, the scheduler fires nothing and Run now is refused
    if !v["experimental"]["automations"].is_boolean() { v["experimental"]["automations"] = json!(false); }
    // the old himalaya account names are no emails: those fall back to the first account
    let known = v["mail"]["accounts"].as_array().unwrap().iter().any(|a| a["email"] == v["mail"]["account"]);
    if !known { v["mail"]["account"] = json!(""); }
    // favicons: the daily check, on by default. tried holds the site each project was fetched for, so it goes once
    if !v["favicons"].is_object() { v["favicons"] = json!({}); }
    if !v["favicons"]["on"].is_boolean() { v["favicons"]["on"] = json!(true); }
    if !v["favicons"]["last"].as_str().is_some_and(|d| d.len() == 10 && d.chars().all(|c| c.is_ascii_digit() || c == '-')) { v["favicons"]["last"] = json!(""); }
    if !v["favicons"]["tried"].is_object() { v["favicons"]["tried"] = json!({}); }
    v["favicons"]["tried"].as_object_mut().unwrap().retain(|_, s| s.as_str().is_some_and(|s| s.len() <= 253));
    if !v["language"].as_str().is_some_and(|l| l == "system" || LANGS.contains(&l)) { v["language"] = json!("system"); }
    if !v["theme"].as_str().is_some_and(|t| ["system", "light", "dark"].contains(&t)) { v["theme"] = json!("system"); }
    if !v["accent"].as_str().is_some_and(|a| ["relay", "graphite"].contains(&a)) { v["accent"] = json!("relay"); }
    // Settings › Shortcuts: command id -> its bindings, at most three short strings each
    if !v["shortcuts"].is_object() { v["shortcuts"] = json!({}); }
    v["shortcuts"].as_object_mut().unwrap().retain(|id, keys| id.len() <= 40 && keys.as_array().is_some_and(|k| k.len() <= 3 && k.iter().all(|x| x.as_str().is_some_and(|x| x.len() <= 40))));
    if !v["terminal"].as_str().is_some_and(|t| t == "auto" || TERMINALS.iter().any(|(id, _)| *id == t)) { v["terminal"] = json!("auto"); }
    // work machines (machines.rs): only complete ones, a broken entry is dropped rather than half used
    if !v["machines"].is_array() { v["machines"] = json!([]); }
    v["machines"].as_array_mut().unwrap().iter_mut().for_each(machines::normalize);
    v["machines"].as_array_mut().unwrap().retain(machines::valid);
    // where new conversations run: "" this Mac, or a paired machine's id (not one for shared vaults only)
    let known = machines::runners(&v).any(|m| m["id"] == v["machines_default"]);
    if !known { v["machines_default"] = json!(""); }
    // where the orchestrator's new workers run, likewise
    if v["orch"]["machine"].is_string() && !machines::runners(&v).any(|m| m["id"] == v["orch"]["machine"]) { v["orch"]["machine"] = json!(""); }
    let ids: Vec<String> = machines::runners(&v).filter_map(|m| m["id"].as_str().map(String::from)).collect();
    machines::automations_home(&mut v, |m| ids.iter().any(|i| i == m));
    v
}

// ---------- UI language: the settings' "language", or "system" for the first macOS preferred language
// the app has, else English. The webview gets it from ui_lang rather than navigator.language, which
// WKWebView derives from the app bundle's localizations. Same list as src/i18n.ts.
const LANGS: [&str; 4] = ["en", "nl", "fr", "de"];
fn ui_lang_of(settings: &Value) -> &'static str {
    let pick = |l: &str| LANGS.iter().copied().find(|x| l.split(['-', '_']).next().is_some_and(|p| p.eq_ignore_ascii_case(x)));
    settings["language"].as_str().and_then(|l| LANGS.iter().copied().find(|x| *x == l))
        .or_else(|| sys_locale::get_locales().find_map(|l| pick(&l)))
        .unwrap_or("en")
}
#[tauri::command]
fn ui_lang(state: State<App>) -> &'static str { ui_lang_of(&state.settings.lock().unwrap()) }

/// Native strings (menu bar, window title, errors) in LANGS order. The menu follows the macOS names.
const TEXT: &[(&str, [&str; 4])] = &[
    ("settings", ["Settings…", "Instellingen…", "Réglages…", "Einstellungen…"]),
    ("settings.title", ["Settings", "Instellingen", "Réglages", "Einstellungen"]),
    ("about", ["About Relay", "Over Relay", "À propos de Relay", "Über Relay"]),
    ("check_updates", ["Check for Updates…", "Zoek naar updates…", "Rechercher des mises à jour…", "Nach Updates suchen…"]),
    ("upd.nothing", ["No update to install, check again first.", "Geen update om te installeren, zoek eerst opnieuw.", "Aucune mise à jour à installer, vérifiez d'abord à nouveau.", "Kein Update zum Installieren, zuerst erneut suchen."]),
    ("upd.recording", ["A meeting is being recorded: install the update when it is done.", "Er wordt een meeting opgenomen: installeer de update als die klaar is.", "Une réunion est en cours d'enregistrement : installez la mise à jour quand elle est terminée.", "Eine Besprechung wird aufgenommen: installiere das Update, wenn sie vorbei ist."]),
    ("upd.dev", ["A development build does not update itself.", "Een ontwikkelbuild werkt zichzelf niet bij.", "Une version de développement ne se met pas à jour.", "Ein Entwicklungsbuild aktualisiert sich nicht selbst."]),
    ("upd.agentManual", ["Relay cannot tell how this program was installed: update it the way you installed it.", "Relay kan niet zien hoe dit programma geïnstalleerd is: werk het bij zoals je het installeerde.", "Relay ne sait pas comment ce programme a été installé : mettez-le à jour comme vous l'avez installé.", "Relay erkennt nicht, wie dieses Programm installiert wurde: aktualisiere es so, wie du es installiert hast."]),
    ("hide", ["Hide Relay", "Verberg Relay", "Masquer Relay", "Relay ausblenden"]),
    ("hide_others", ["Hide Others", "Verberg andere", "Masquer les autres", "Andere ausblenden"]),
    ("show_all", ["Show All", "Toon alles", "Tout afficher", "Alle einblenden"]),
    ("quit", ["Quit Relay", "Stop Relay", "Quitter Relay", "Relay beenden"]),
    ("edit", ["Edit", "Wijzig", "Édition", "Bearbeiten"]),
    ("undo", ["Undo", "Herstel", "Annuler", "Widerrufen"]),
    ("redo", ["Redo", "Opnieuw", "Rétablir", "Wiederholen"]),
    ("cut", ["Cut", "Knip", "Couper", "Ausschneiden"]),
    ("copy", ["Copy", "Kopieer", "Copier", "Kopieren"]),
    ("paste", ["Paste", "Plak", "Coller", "Einsetzen"]),
    ("select_all", ["Select All", "Selecteer alles", "Tout sélectionner", "Alles auswählen"]),
    ("window", ["Window", "Venster", "Fenêtre", "Fenster"]),
    ("minimize", ["Minimize", "Minimaliseer", "Placer dans le Dock", "Im Dock ablegen"]),
    ("zoom", ["Zoom", "Zoom", "Réduire/agrandir", "Zoomen"]),
    ("fullscreen", ["Enter Full Screen", "Volledig scherm", "Passer en mode plein écran", "Vollbildmodus"]),
    ("chat", ["Conversation", "Gesprek", "Conversation", "Gespräch"]),
    ("new_general", ["New General Conversation", "Nieuw algemeen gesprek", "Nouvelle conversation générale", "Neues allgemeines Gespräch"]),
    ("new_project", ["New Conversation in This Project", "Nieuw gesprek in dit project", "Nouvelle conversation dans ce projet", "Neues Gespräch in diesem Projekt"]),
    ("reopen_chat", ["Reopen Archived Conversation", "Heropen gearchiveerd gesprek", "Rouvrir la conversation archivée", "Archiviertes Gespräch öffnen"]),
    ("new_window", ["New Window", "Nieuw venster", "Nouvelle fenêtre", "Neues Fenster"]),
    ("record_now", ["Record a Meeting Now", "Nu een meeting opnemen", "Enregistrer une réunion maintenant", "Jetzt ein Meeting aufnehmen"]),
    ("close_chat", ["Archive Conversation", "Archiveer gesprek", "Archiver la conversation", "Gespräch archivieren"]),
    ("run_setup", ["Set Up Vault…", "Vault instellen…", "Configurer la vault…", "Vault einrichten…"]),
    ("err.no_vault", ["No vault: work-state.md not found in {v}", "Geen vault: work-state.md niet gevonden in {v}",
        "Pas de coffre : work-state.md introuvable dans {v}", "Kein Vault: work-state.md nicht gefunden in {v}"]),
    ("err.vault_config", ["{v}. Repair the file or put a copy back: until then agents cannot use extensions", "{v}. Herstel het bestand of zet een kopie terug: tot dan kunnen agents geen extensies gebruiken",
        "{v}. Réparez le fichier ou remettez une copie : d'ici là, les agents ne peuvent pas utiliser les extensions", "{v}. Repariere die Datei oder spiele eine Kopie zurück: Bis dahin können Agents keine Erweiterungen verwenden"]),
    ("err.damaged", ["Relay could not read a file in its data folder and started without it. It is kept there as {v}", "Relay kon een bestand in zijn gegevensmap niet lezen en is zonder gestart. Het staat er nog als {v}",
        "Relay n'a pas pu lire un fichier de son dossier de données et a démarré sans lui. Il y est conservé sous le nom {v}", "Relay konnte eine Datei in seinem Datenordner nicht lesen und ist ohne sie gestartet. Sie liegt dort noch als {v}"]),
    ("err.refence_terminals", ["{v} terminal tab(s) run a conversation: close them first, adding a vault or workspace restarts every conversation", "{v} terminaltab(s) draaien een gesprek: sluit ze eerst, een vault of workspace toevoegen herstart elk gesprek",
        "{v} onglet(s) de terminal font tourner une conversation : fermez-les d'abord, ajouter un coffre ou un espace de travail redémarre chaque conversation", "{v} Terminal-Tab(s) führen ein Gespräch aus: schließe sie zuerst, einen Vault oder Workspace hinzuzufügen startet jedes Gespräch neu"]),
    ("err.vault_pick", ["Pick a folder for the vault", "Kies een map voor de vault", "Choisissez un dossier pour le coffre", "Wähle einen Ordner für den Vault"]),
    ("err.vault_protected", ["A vault folder may not hold Relay's data, a Claude folder or your home folder, nor lie inside them: {v}", "Een vaultmap mag Relays gegevens, een Claude-map of je thuismap niet bevatten en er niet in liggen: {v}",
        "Un dossier de coffre ne peut pas contenir les données de Relay, un dossier Claude ou votre dossier personnel, ni s'y trouver : {v}", "Ein Vault-Ordner darf weder Relays Daten, einen Claude-Ordner noch deinen Benutzerordner enthalten oder darin liegen: {v}"]),
    ("err.vault_not_empty", ["{v} is not empty: a workspace you join starts in an empty folder", "{v} is niet leeg: een workspace waar je lid van wordt, begint in een lege map",
        "{v} n'est pas vide : un espace de travail rejoint commence dans un dossier vide", "{v} ist nicht leer: Ein Workspace, dem du beitrittst, beginnt in einem leeren Ordner"]),
    ("err.vault_unknown", ["{v} is not one of the vaults or workspaces here", "{v} is geen van de vaults of workspaces hier",
        "{v} n'est pas un des coffres ou espaces de travail ici", "{v} ist keiner der Vaults oder Workspaces hier"]),
    ("err.admin_only", ["Only an admin of this workspace can repair it", "Alleen een admin van deze workspace kan hem herstellen",
        "Seul un admin de cet espace de travail peut le réparer", "Nur ein Admin dieses Workspace kann ihn reparieren"]),
    ("err.vault_adding", ["A vault or workspace is being added: send again in a moment", "Er wordt een vault of workspace toegevoegd: stuur zo meteen opnieuw",
        "Un coffre ou un espace de travail est en cours d'ajout : renvoyez dans un instant", "Ein Vault oder Workspace wird gerade hinzugefügt: sende gleich noch einmal"]),
    ("err.refence_busy", ["A conversation is still working: adding a vault or workspace restarts every conversation, try again when its turn has ended", "Een gesprek is nog bezig: een vault of workspace toevoegen herstart elk gesprek, probeer opnieuw als de beurt klaar is",
        "Une conversation travaille encore : ajouter un coffre ou un espace de travail redémarre chaque conversation, réessayez quand son tour est fini", "Ein Gespräch arbeitet noch: Einen Vault oder Workspace hinzuzufügen startet jedes Gespräch neu, versuche es nach dem Ende seiner Runde erneut"]),
    ("err.unfenceable_vault", ["A vault folder may not have [ ] * or ? in its path, and on Windows it must be on a drive letter, not a network share: {v}. Relay could not keep conversations out of it", "Een vaultmap mag geen [ ] * of ? in het pad hebben, en moet op Windows op een stationsletter staan, niet op een netwerkshare: {v}. Relay kan gesprekken er dan niet buiten houden",
        "Un dossier de coffre ne peut pas contenir [ ] * ou ? dans son chemin, et sous Windows il doit être sur une lettre de lecteur, pas sur un partage réseau : {v}. Relay ne pourrait pas en tenir les conversations à l'écart", "Ein Vault-Ordner darf kein [ ] * oder ? im Pfad haben und muss unter Windows auf einem Laufwerksbuchstaben liegen, nicht auf einer Netzwerkfreigabe: {v}. Relay könnte Gespräche nicht davon fernhalten"]),
    ("err.nested_vault", ["One folder lies inside the other: {v}. Each vault and workspace needs its own folder, so a conversation in one cannot see the other",
        "De ene map ligt in de andere: {v}. Elke vault en workspace heeft een eigen map nodig, zodat een gesprek in de ene de andere niet ziet",
        "Un dossier se trouve dans l'autre : {v}. Chaque coffre et espace de travail a besoin de son propre dossier, pour qu'une conversation dans l'un ne voie pas l'autre",
        "Ein Ordner liegt im anderen: {v}. Jeder Vault und Workspace braucht einen eigenen Ordner, damit ein Gespräch im einen den anderen nicht sieht"]),
    ("err.rem_gone", ["This reminder no longer exists, the list is refreshed", "Deze reminder bestaat niet meer, de lijst is ververst",
        "Ce rappel n'existe plus, la liste est actualisée", "Diese Erinnerung gibt es nicht mehr, die Liste wurde aktualisiert"]),
    ("err.rem_date", ["Date not understood", "Datum niet begrepen", "Date non comprise", "Datum nicht verstanden"]),
    ("err.rem_repeat", ["Repeat not understood, use for example 14d, 2w or 1m", "Herhaling niet begrepen, gebruik bijvoorbeeld 14d, 2w of 1m",
        "Répétition non comprise, utilisez par exemple 14d, 2w ou 1m", "Wiederholung nicht verstanden, zum Beispiel 14d, 2w oder 1m"]),
    ("err.rem_text", ["The reminder needs a text (max 2000 characters) and a project name without [ ] or |",
        "De reminder heeft een tekst nodig (max 2000 tekens) en een projectnaam zonder [ ] of |",
        "Le rappel a besoin d'un texte (2000 caractères max.) et d'un nom de projet sans [ ] ni |",
        "Die Erinnerung braucht einen Text (max. 2000 Zeichen) und einen Projektnamen ohne [ ] oder |"]),
    ("tray.open", ["Open Relay", "Open Relay", "Ouvrir Relay", "Relay öffnen"]),
    ("tray.capture", ["Quick capture", "Snel vastleggen", "Capture rapide", "Schnell erfassen"]),
    ("tray.recording", ["Recording", "Opname", "Enregistrement", "Aufnahme"]),
    ("tray.rec_open", ["Open meeting", "Meeting openen", "Ouvrir la réunion", "Meeting öffnen"]),
    ("tray.rec_stop", ["Stop recording", "Opname stoppen", "Arrêter l'enregistrement", "Aufnahme stoppen"]),
    ("capture", ["Capture", "Vastleggen", "Capture", "Erfassen"]),
    ("tray.late", ["Overdue", "Vervallen", "En retard", "Überfällig"]),
    ("tray.today", ["Today", "Vandaag", "Aujourd'hui", "Heute"]),
    ("tray.tomorrow", ["Tomorrow", "Morgen", "Demain", "Morgen"]),
    ("tray.week", ["This week", "Deze week", "Cette semaine", "Diese Woche"]),
    ("tray.later", ["Later", "Later", "Plus tard", "Später"]),
    ("tray.more", ["More", "Meer", "Plus", "Mehr"]),
    ("tray.none", ["No reminders", "Geen reminders", "Aucun rappel", "Keine Erinnerungen"]),
    ("tray.done", ["✓ Done", "✓ Klaar", "✓ Fait", "✓ Erledigt"]),
    ("tray.to_tomorrow", ["→ Tomorrow", "→ Morgen", "→ Demain", "→ Morgen"]),
    ("tray.to_monday", ["→ Monday", "→ Maandag", "→ Lundi", "→ Montag"]),
    ("tray.plus_week", ["→ +1 week", "→ +1 week", "→ +1 semaine", "→ +1 Woche"]),
    ("tray.plus_month", ["→ +1 month", "→ +1 maand", "→ +1 mois", "→ +1 Monat"]),
    ("tray.drop", ["✕ Drop", "✕ Schrappen", "✕ Supprimer", "✕ Verwerfen"]),
    ("err.note", ["No note '{v}' in the vault", "Geen note '{v}' in de vault", "Aucune note '{v}' dans le coffre", "Keine Notiz '{v}' im Vault"]),
    ("err.vault_dest_used", ["{v} already has other files in it, choose your own vault instead", "{v} bevat al andere bestanden, kies je eigen vault", "{v} contient déjà d'autres fichiers, choisissez votre propre coffre", "{v} enthält schon andere Dateien, wähle deinen eigenen Vault"]),
    ("err.no_vault_set", ["No vault chosen yet", "Nog geen vault gekozen", "Aucun coffre choisi", "Noch kein Vault gewählt"]),
    ("err.project", ["Invalid project '{v}': icon (max 4 characters), label (max 60) and img (png data url) must be text",
        "Ongeldig project '{v}': icon (max 4 tekens), label (max 60) en img (png data url) moeten tekst zijn",
        "Projet '{v}' invalide : l'icône (4 caractères max.), le nom (60 max.) et img (data url png) doivent être du texte",
        "Ungültiges Projekt '{v}': Symbol (max. 4 Zeichen), Name (max. 60) und img (PNG-Data-URL) müssen Text sein"]),
    ("ws.mentioned", ["{v} mentioned you in a comment", "{v} noemde je in een opmerking", "{v} vous a mentionné dans un commentaire", "{v} hat dich in einem Kommentar erwähnt"]),
    ("ws.mentionedPush", ["You were mentioned in a comment", "Je werd genoemd in een opmerking", "Vous avez été mentionné dans un commentaire", "Du wurdest in einem Kommentar erwähnt"]),
    ("err.override", ["Invalid override '{v}'", "Ongeldige override '{v}'", "Remplacement '{v}' invalide", "Ungültige Zuordnung '{v}'"]),
    ("err.empty", ["empty message", "leeg bericht", "message vide", "leere Nachricht"]),
    ("slack.only", ["Only {v} can ask Relay here.", "Alleen {v} kan Relay hier iets vragen.", "Seul·e {v} peut interroger Relay ici.", "Nur {v} kann Relay hier fragen."]),
    ("slack.looking", ["Looking into it in {v}.", "Ik zoek het uit in {v}.", "Je regarde ça dans {v}.", "Ich sehe mir das in {v} an."]),
    ("slack.fileOnly", ["I can't open files from Slack. Tell me in words what you need.", "Ik kan geen bestanden uit Slack openen. Zeg in woorden wat je nodig hebt.", "Je ne peux pas ouvrir les fichiers de Slack. Dites-moi en quelques mots ce qu'il vous faut.", "Ich kann keine Dateien aus Slack öffnen. Sag mir in Worten, was du brauchst."]),
    ("slack.general", ["General", "Algemeen", "Général", "Allgemein"]),
    ("slack.p.title", ["Ask Relay about {v}", "Vraag Relay over {v}", "Demande à Relay sur {v}", "Frag Relay zu {v}"]),
    ("slack.p.titleAll", ["Ask Relay", "Vraag het Relay", "Demande à Relay", "Frag Relay"]),
    ("slack.p.open", ["What's open in {v}?", "Wat staat er open in {v}?", "Qu'est-ce qui est ouvert dans {v} ?", "Was ist in {v} offen?"]),
    ("slack.p.week", ["What changed in {v} this week?", "Wat is er deze week veranderd in {v}?", "Qu'est-ce qui a changé dans {v} cette semaine ?", "Was hat sich diese Woche in {v} geändert?"]),
    ("slack.p.next", ["What should I pick up next in {v}?", "Wat pak ik best als volgende op in {v}?", "Que devrais-je prendre ensuite dans {v} ?", "Was sollte ich in {v} als Nächstes angehen?"]),
    ("slack.p.today", ["What's on my plate today?", "Wat staat er vandaag op mijn bord?", "Qu'est-ce que j'ai au programme aujourd'hui ?", "Was steht heute bei mir an?"]),
    ("slack.p.weekAll", ["What changed this week?", "Wat is er deze week veranderd?", "Qu'est-ce qui a changé cette semaine ?", "Was hat sich diese Woche geändert?"]),
    ("slack.p.waiting", ["What is waiting for me?", "Wat wacht er op mij?", "Qu'est-ce qui m'attend ?", "Was wartet auf mich?"]),
    ("slack.ownThread", ["This conversation runs with the owner's permissions. Ask in a new thread.", "Dit gesprek loopt met de rechten van de eigenaar. Vraag het in een nieuwe thread.", "Cette conversation tourne avec les droits du propriétaire. Pose ta question dans un nouveau fil.", "Dieses Gespräch läuft mit den Rechten des Besitzers. Frag in einem neuen Thread."]),
    ("slack.failed", ["Relay could not take this on: {v}", "Relay kon dit niet oppakken: {v}", "Relay n'a pas pu s'en charger : {v}", "Relay konnte das nicht übernehmen: {v}"]),
    ("slack.cut", ["Cut short: the full answer is in Relay.", "Ingekort: het volledige antwoord staat in Relay.", "Abrégé : la réponse complète est dans Relay.", "Gekürzt: die ganze Antwort ist in Relay."]),
    ("slack.waiting", ["Waiting for {v} to approve.", "Wacht op goedkeuring van {v}.", "En attente de l'accord de {v}.", "Wartet auf die Freigabe von {v}."]),
    ("slack.dm.asked", ["{name} asked in {where}:", "{name} vroeg in {where}:", "{name} a demandé dans {where} :", "{name} hat in {where} gefragt:"]),
    ("slack.dm.in_dm", ["a direct message", "een privébericht", "un message direct", "einer Direktnachricht"]),
    ("slack.dm.fallback", ["{name} asks for your approval in Relay.", "{name} vraagt je goedkeuring in Relay.", "{name} demande votre accord dans Relay.", "{name} bittet in Relay um deine Freigabe."]),
    ("slack.dm.dispatch", ["Start a worker in {v}, in its own worktree:", "Een worker starten in {v}, in een eigen worktree:", "Lancer un worker dans {v}, dans son propre worktree :", "Einen Worker in {v} starten, in einem eigenen Worktree:"]),
    ("slack.dm.only_relay", ["Approve this in Relay: Slack may only allow work inside the worker's worktree.", "Keur dit goed in Relay: vanuit Slack kan alleen werk binnen de worktree van de worker.", "À approuver dans Relay : Slack n'autorise que le travail dans le worktree du worker.", "Bitte in Relay freigeben: Slack erlaubt nur Arbeit im Worktree des Workers."]),
    ("slack.dm.allow", ["Allow", "Toestaan", "Autoriser", "Erlauben"]),
    ("slack.dm.deny", ["Deny", "Weigeren", "Refuser", "Ablehnen"]),
    ("slack.dm.open", ["Open in Relay", "Openen in Relay", "Ouvrir dans Relay", "In Relay öffnen"]),
    ("slack.dm.allowed", ["Allowed in {v}", "Toegestaan in {v}", "Autorisé dans {v}", "Erlaubt in {v}"]),
    ("slack.dm.denied", ["Denied in {v}", "Geweigerd in {v}", "Refusé dans {v}", "Abgelehnt in {v}"]),
    ("slack.dm.answered", ["Answered in {v}", "Beantwoord in {v}", "Répondu dans {v}", "Beantwortet in {v}"]),
    ("slack.dm.gone", ["No longer waiting for an answer.", "Wacht niet meer op een antwoord.", "N'attend plus de réponse.", "Wartet nicht mehr auf eine Antwort."]),
    ("slack.dm.phone", ["Relay on your phone", "Relay op je telefoon", "Relay sur votre téléphone", "Relay auf deinem Handy"]),
    ("err.slack_tokens", ["Paste the app-level token (xapp-…) and the bot token (xoxb-…)", "Plak het app-level token (xapp-…) en het bot token (xoxb-…)", "Collez le jeton au niveau de l'app (xapp-…) et le jeton du bot (xoxb-…)", "Füge das App-Level-Token (xapp-…) und das Bot-Token (xoxb-…) ein"]),
    ("err.slack_me", ["A Slack member ID starts with U or W, letters and digits only", "Een Slack-lid-ID begint met U of W, enkel letters en cijfers", "Un ID de membre Slack commence par U ou W, lettres et chiffres uniquement", "Eine Slack-Mitglieds-ID beginnt mit U oder W, nur Buchstaben und Ziffern"]),
    ("err.slack", ["Slack: {v}", "Slack: {v}", "Slack : {v}", "Slack: {v}"]),
    ("err.gh_owners", ["GitHub: at most 10 owners, only letters, digits and -", "GitHub: hoogstens 10 owners, enkel letters, cijfers en -", "GitHub : 10 propriétaires au plus, uniquement lettres, chiffres et -", "GitHub: höchstens 10 Owner, nur Buchstaben, Ziffern und -"]),
    ("err.secret_chars", ["A secret may only contain printable ASCII characters", "Een geheim mag enkel afdrukbare ASCII-tekens bevatten", "Un secret ne peut contenir que des caractères ASCII imprimables", "Ein Geheimnis darf nur druckbare ASCII-Zeichen enthalten"]),
    ("err.plugin_start", ["Could not start the plugin: {v}", "Kon de plug-in niet starten: {v}", "Impossible de démarrer le plugin : {v}", "Das Plugin konnte nicht gestartet werden: {v}"]),
    ("err.plugin_exit", ["The plugin stopped", "De plug-in is gestopt", "Le plugin s'est arrêté", "Das Plugin wurde beendet"]),
    ("err.plugin_timeout", ["The plugin did not answer in time", "De plug-in antwoordde niet op tijd", "Le plugin n'a pas répondu à temps", "Das Plugin hat nicht rechtzeitig geantwortet"]),
    ("err.plugin_not_mcp", ["This program does not answer as an MCP server", "Dit programma antwoordt niet als MCP-server", "Ce programme ne répond pas comme un serveur MCP", "Dieses Programm antwortet nicht als MCP-Server"]),
    ("err.plugin_unknown", ["Unknown plugin '{v}'", "Onbekende plug-in '{v}'", "Plugin inconnu '{v}'", "Unbekanntes Plugin '{v}'"]),
    ("err.plugin_off", ["{v} is switched off", "{v} staat uit", "{v} est désactivé", "{v} ist ausgeschaltet"]),
    ("err.plugin_bad", ["The plugin '{v}' is not set up correctly", "De plug-in '{v}' is niet juist ingesteld", "Le plugin « {v} » n'est pas configuré correctement", "Das Plugin „{v}“ ist nicht richtig eingerichtet"]),
    ("err.plugin_tool", ["The tool '{v}' is not allowed for this plugin", "De tool '{v}' is niet toegelaten voor deze plug-in", "L'outil « {v} » n'est pas autorisé pour ce plugin", "Das Tool „{v}“ ist für dieses Plugin nicht erlaubt"]),
    ("err.plugin_view", ["'{v}' is not a view this plugin can show", "'{v}' is geen weergave die deze plug-in kan tonen", "« {v} » n'est pas une vue que ce plugin peut afficher", "„{v}“ ist keine Ansicht, die dieses Plugin zeigen kann"]),
    ("err.token_chars", ["The token may only contain letters, digits, - and _", "Het token mag enkel letters, cijfers, - en _ bevatten", "Le jeton ne peut contenir que des lettres, des chiffres, - et _", "Das Token darf nur Buchstaben, Ziffern, - und _ enthalten"]),
    ("err.keychain", ["Could not save the token in the keychain", "Kon het token niet in de sleutelhanger bewaren", "Impossible d'enregistrer le jeton dans le trousseau", "Das Token konnte nicht im Schlüsselbund gespeichert werden"]),
    ("err.claude_json", ["~/.claude.json not found or unreadable", "~/.claude.json niet gevonden of onleesbaar", "~/.claude.json introuvable ou illisible", "~/.claude.json nicht gefunden oder nicht lesbar"]),
    ("err.call", ["This {v} call is not allowed", "Deze {v}-oproep is niet toegelaten", "Cet appel {v} n'est pas autorisé", "Dieser {v}-Aufruf ist nicht erlaubt"]),
    ("err.no_provider", ["Unknown integration '{v}'", "Onbekende integratie '{v}'", "Intégration inconnue '{v}'", "Unbekannte Integration '{v}'"]),
    ("err.board_map", ["Invalid board for project '{v}'", "Ongeldig bord voor project '{v}'", "Tableau invalide pour le projet '{v}'", "Ungültiges Board für Projekt '{v}'"]),
    ("err.no_token", ["No {v} token. Fill it in under Relay › Settings… › Integrations.", "Geen {v}-token. Vul het in bij Relay › Instellingen… › Integraties.", "Aucun jeton {v}. Renseignez-le dans Relay › Réglages… › Intégrations.", "Kein {v}-Token. Trag es unter Relay › Einstellungen… › Integrationen ein."]),
    ("err.down", ["{p} unreachable: {v}", "{p} niet bereikbaar: {v}", "{p} injoignable : {v}", "{p} nicht erreichbar: {v}"]),
    ("err.maybe", ["{p} did not answer in time, but it may have been done: check in {p} before you try again.", "{p} antwoordde niet op tijd, maar het kan toch gelukt zijn: kijk in {p} voor je het opnieuw probeert.", "{p} n'a pas répondu à temps, mais c'est peut-être fait : vérifiez dans {p} avant de réessayer.", "{p} hat nicht rechtzeitig geantwortet, aber es kann trotzdem erledigt sein: sieh in {p} nach, bevor du es erneut versuchst."]),
    ("err.no_gh", ["gh not found. Install it with `brew install gh`.", "gh niet gevonden. Installeer het met `brew install gh`.", "gh introuvable. Installez-le avec `brew install gh`.", "gh nicht gefunden. Installiere es mit `brew install gh`."]),
    ("err.update_dev", ["A development build has no release to update a machine from: use the commands below.", "Een ontwikkelbuild heeft geen release om een machine mee bij te werken: gebruik de commando's hieronder.", "Une version de développement n'a pas de release pour mettre une machine à jour : utilisez les commandes ci-dessous.", "Ein Entwicklungsbuild hat kein Release, um eine Maschine zu aktualisieren: nutze die Befehle unten."]),
    ("err.update_old", ["This relay-server cannot update from Relay yet: update it once with the commands below, after that it can.", "Deze relay-server kan nog niet bijgewerkt worden vanuit Relay: werk hem één keer bij met de commando's hieronder, daarna wel.", "Ce relay-server ne se met pas encore à jour depuis Relay : mettez-le à jour une fois avec les commandes ci-dessous, ensuite oui.", "Dieser relay-server lässt sich noch nicht aus Relay aktualisieren: aktualisiere ihn einmal mit den Befehlen unten, danach schon."]),
    ("err.update_back", ["Updated, but the machine does not answer with the new version yet. Try Refresh in a moment.", "Bijgewerkt, maar de machine antwoordt nog niet met de nieuwe versie. Probeer zo dadelijk Vernieuwen.", "Mis à jour, mais la machine ne répond pas encore avec la nouvelle version. Réessayez Actualiser dans un instant.", "Aktualisiert, aber die Maschine antwortet noch nicht mit der neuen Version. Versuch gleich Aktualisieren."]),
    ("err.gh_login", ["Not signed in to gh. Run `gh auth login` in the terminal.", "Niet ingelogd bij gh. Voer `gh auth login` uit in de terminal.", "Pas connecté à gh. Lancez `gh auth login` dans le terminal.", "Nicht bei gh angemeldet. Führe `gh auth login` im Terminal aus."]),
    ("err.no_gcloud", ["gcloud not found. Install the Google Cloud CLI with `brew install --cask gcloud-cli`.", "gcloud niet gevonden. Installeer de Google Cloud CLI met `brew install --cask gcloud-cli`.", "gcloud introuvable. Installez la CLI Google Cloud avec `brew install --cask gcloud-cli`.", "gcloud nicht gefunden. Installiere die Google Cloud CLI mit `brew install --cask gcloud-cli`."]),
    ("err.gcloud_login", ["Not signed in to gcloud. Run `gcloud auth login` in the terminal.", "Niet ingelogd bij gcloud. Voer `gcloud auth login` uit in de terminal.", "Pas connecté à gcloud. Lancez `gcloud auth login` dans le terminal.", "Nicht bei gcloud angemeldet. Führe `gcloud auth login` im Terminal aus."]),
    ("err.login_remote", ["This conversation runs on another machine. Sign in there: run claude on that machine, then type /login.", "Dit gesprek draait op een andere machine. Log daar in: voer claude uit op die machine en typ /login.", "Cette conversation tourne sur une autre machine. Connectez-vous là-bas : lancez claude sur cette machine, puis tapez /login.", "Diese Unterhaltung läuft auf einer anderen Maschine. Melde dich dort an: Starte claude auf der Maschine und tippe /login."]),
    ("err.login_manual", ["This agent has no login Relay can start. Sign in from its own command line.", "Deze agent heeft geen login die Relay kan starten. Log in via zijn eigen commandoregel.", "Cet agent n'a pas de connexion que Relay peut lancer. Connectez-vous depuis sa ligne de commande.", "Dieser Agent hat keine Anmeldung, die Relay starten kann. Melde dich über seine Kommandozeile an."]),
    ("err.login_failed", ["Signing in did not finish. Try again.", "Het inloggen is niet afgerond. Probeer opnieuw.", "La connexion n'a pas abouti. Réessayez.", "Die Anmeldung wurde nicht abgeschlossen. Versuch es noch einmal."]),
    ("err.bad_repo", ["Invalid repo", "Ongeldige repo", "Dépôt invalide", "Ungültiges Repo"]),
    ("err.mail_pw", ["The app password is the 16-letter code Google showed (spaces are fine)", "Het app-wachtwoord is de code van 16 letters die Google toonde (spaties mogen)",
        "Le mot de passe d'application est le code de 16 lettres affiché par Google (les espaces sont acceptés)", "Das App-Passwort ist der 16-stellige Code, den Google angezeigt hat (Leerzeichen sind ok)"]),
    ("err.mail_pw_any", ["The password must be 1 to 256 characters, without control characters", "Het wachtwoord moet 1 tot 256 tekens zijn, zonder stuurtekens", "Le mot de passe doit faire de 1 à 256 caractères, sans caractères de contrôle", "Das Passwort muss 1 bis 256 Zeichen lang sein, ohne Steuerzeichen"]),
    ("err.no_mail_account", ["Mail: no account set up. Add one under Relay › Settings… › Integrations › Mail.", "Mail: nog geen account. Voeg er een toe bij Relay › Instellingen… › Integraties › Mail.", "Mail : aucun compte. Ajoutez-en un dans Relay › Réglages… › Intégrations › Mail.", "Mail: noch kein Konto. Füge eins unter Relay › Einstellungen… › Integrationen › Mail hinzu."]),
    ("err.bad_mail", ["Invalid mail id", "Ongeldige mail-id", "Identifiant de mail invalide", "Ungültige Mail-ID"]),
    ("err.mail_account", ["Mail: invalid account (email, server, port, keychain service and account, at most 5 accounts)", "Mail: ongeldig account (e-mail, server, poort, sleutelhangerdienst en -account, hoogstens 5 accounts)", "Mail : compte invalide (e-mail, serveur, port, service et compte du trousseau, 5 comptes au plus)", "Mail: ungültiges Konto (E-Mail, Server, Port, Schlüsselbunddienst und -konto, höchstens 5 Konten)"]),
    ("err.no_pr", ["PR not found", "PR niet gevonden", "PR introuvable", "PR nicht gefunden"]),
    ("err.no_agent", ["Unknown agent '{v}'", "Onbekende agent '{v}'", "Agent inconnu '{v}'", "Unbekannter Agent '{v}'"]),
    ("err.no_import", ["Claude Code has no {v} MCP server with credentials", "Claude Code heeft geen {v}-MCP-server met inloggegevens", "Claude Code n'a pas de serveur MCP {v} avec des identifiants", "Claude Code hat keinen {v}-MCP-Server mit Zugangsdaten"]),
    ("err.no_job_agent", ["This needs Claude Code or Codex switched on under Agents", "Dit heeft Claude Code of Codex nodig, aangezet onder Agents", "Il faut Claude Code ou Codex, activé dans Agents", "Dafür muss Claude Code oder Codex unter Agents eingeschaltet sein"]),
    ("err.agent_none", ["Switch on at least one agent", "Zet minstens één agent aan", "Activez au moins un agent", "Schalte mindestens einen Agenten ein"]),
    ("err.agent_account", ["{v}: an account needs a name of 1 to 40 characters and an absolute folder", "{v}: een account heeft een naam van 1 tot 40 tekens en een absolute map nodig", "{v} : un compte a besoin d'un nom de 1 à 40 caractères et d'un dossier absolu", "{v}: ein Konto braucht einen Namen mit 1 bis 40 Zeichen und einen absoluten Ordner"]),
    ("err.answers_idle", ["Send a message first: this is set on the running conversation", "Stuur eerst een bericht: dit wordt op het lopende gesprek ingesteld", "Envoyez d'abord un message : ce réglage se fait sur la conversation en cours", "Sende zuerst eine Nachricht: das wird an der laufenden Unterhaltung eingestellt"]),
    ("err.answers_old", ["This conversation's agent was started by an older Relay: it takes this once it has restarted", "De agent van dit gesprek is door een oudere Relay gestart: dit kan zodra hij herstart is", "L'agent de cette conversation a été lancé par un Relay plus ancien : ce sera possible après son redémarrage", "Der Agent dieser Unterhaltung wurde von einem älteren Relay gestartet: das geht, sobald er neu gestartet ist"]),
    ("err.answers_offline", ["There is no connection to the conversation right now: nothing was changed", "Er is nu geen verbinding met het gesprek: er is niets gewijzigd", "Pas de connexion à la conversation pour le moment : rien n'a été modifié", "Gerade keine Verbindung zur Unterhaltung: nichts wurde geändert"]),
    ("err.agent_pin", ["That account is not in Settings › Agents any more", "Dat account staat niet meer in Instellingen › Agents", "Ce compte n'est plus dans Réglages › Agents", "Dieses Konto ist nicht mehr unter Einstellungen › Agents"]),
    ("err.agent_account_dir", ["{v}: each account needs its own folder, other than {v}’s own", "{v}: elk account heeft een eigen map nodig, niet die van {v} zelf", "{v} : chaque compte a besoin de son propre dossier, autre que celui de {v}", "{v}: jedes Konto braucht einen eigenen Ordner, nicht den von {v} selbst"]),
    ("err.agent_bin", ["{v}: the program path must be absolute", "{v}: het pad naar het programma moet absoluut zijn", "{v} : le chemin du programme doit être absolu", "{v}: der Programmpfad muss absolut sein"]),
    ("err.remote_idle", ["Remote Control needs the conversation to be running: send a message first", "Remote Control heeft een lopend gesprek nodig: stuur eerst een bericht", "Remote Control a besoin d'une conversation en cours : envoyez d'abord un message", "Remote Control braucht ein laufendes Gespräch: Sende zuerst eine Nachricht"]),
    ("err.remote_none", ["Remote Control is not available for this conversation", "Remote Control is niet beschikbaar voor dit gesprek", "Remote Control n'est pas disponible pour cette conversation", "Remote Control ist für dieses Gespräch nicht verfügbar"]),
    ("err.agent_busy", ["Still answering the previous message", "Nog bezig met het vorige bericht", "Encore occupé avec le message précédent", "Noch mit der vorigen Nachricht beschäftigt"]),
    ("err.terminal_win", ["This conversation can't be continued in a terminal on Windows. Continue it in Relay.", "Dit gesprek kan op Windows niet in een terminal verder. Ga verder in Relay.", "Sous Windows, cette conversation ne peut pas se poursuivre dans un terminal. Poursuivez-la dans Relay.", "Diese Unterhaltung kann unter Windows nicht in einem Terminal fortgesetzt werden. Setze sie in Relay fort."]),
    ("err.no_terminal", ["{v} is not installed: pick another terminal in Settings › General", "{v} is niet geïnstalleerd: kies een andere terminal in Instellingen › Algemeen", "{v} n'est pas installé : choisissez un autre terminal dans Réglages › Général", "{v} ist nicht installiert: wähle ein anderes Terminal unter Einstellungen › Allgemein"]),
    ("err.agent_terminal", ["{v} cannot be opened in the terminal", "{v} kan niet in de terminal geopend worden", "{v} ne peut pas s'ouvrir dans le terminal", "{v} lässt sich nicht im Terminal öffnen"]),
    ("err.move_no_session", ["This conversation has not started yet: pick where it runs next to the model", "Dit gesprek is nog niet gestart: kies naast het model waar het loopt", "Cette conversation n'a pas encore commencé : choisissez où elle s'exécute à côté du modèle", "Dieses Gespräch hat noch nicht begonnen: Wähle neben dem Modell, wo es läuft"]),
    ("err.move_not", ["This agent's conversations stay on the machine they started on", "Gesprekken met deze agent blijven op de machine waar ze begonnen", "Les conversations avec cet agent restent sur la machine où elles ont commencé", "Gespräche mit diesem Agenten bleiben auf der Maschine, auf der sie begannen"]),
    ("err.move_other_login", ["{v} is signed in to another ChatGPT account, and a Codex conversation only goes on with the account it began on", "{v} is met een ander ChatGPT-account aangemeld, en een Codex-gesprek gaat alleen verder op het account waarmee het begon", "{v} est connecté à un autre compte ChatGPT, et une conversation Codex ne continue que sur le compte avec lequel elle a commencé", "{v} ist mit einem anderen ChatGPT-Konto angemeldet, und ein Codex-Gespräch läuft nur auf dem Konto weiter, mit dem es begann"]),
    ("err.move_old_server", ["Update the machine first: its version cannot move this agent's conversations", "Werk de machine eerst bij: haar versie kan gesprekken met deze agent niet verhuizen", "Mettez d'abord la machine à jour : sa version ne peut pas déplacer les conversations de cet agent", "Aktualisiere zuerst die Maschine: ihre Version kann Gespräche mit diesem Agenten nicht verschieben"]),
    ("err.move_busy", ["Wait until the turn ends and no card is open, then move it", "Wacht tot de beurt klaar is en er geen kaart openstaat, verhuis het dan", "Attendez la fin du tour et qu'aucune carte ne soit ouverte, puis déplacez-la", "Warte, bis die Runde endet und keine Karte offen ist, dann verschiebe es"]),
    ("err.share_mail", ["A conversation about a mail stays on this Mac, also from the phone", "Een gesprek over een mail blijft op deze Mac, ook voor de telefoon",
        "Une conversation sur un mail reste sur ce Mac, aussi pour le téléphone", "Ein Gespräch über eine Mail bleibt auf diesem Mac, auch für das Telefon"]),
    ("err.share_machine", ["This conversation runs on {v}: the phone sees it there already", "Dit gesprek loopt op {v}: de telefoon ziet het daar al",
        "Cette conversation tourne sur {v} : le téléphone la voit déjà là-bas", "Dieses Gespräch läuft auf {v}: das Telefon sieht es dort schon"]),
    ("err.share_orch", ["Only a conversation of the app can be shared with the phone", "Alleen een gesprek van de app kan met de telefoon gedeeld worden",
        "Seule une conversation de l'app peut être partagée avec le téléphone", "Nur ein Gespräch der App kann mit dem Telefon geteilt werden"]),
    ("err.share_no_phone", ["Add a phone first: Settings › Machines › Add phone (a phone added before this version: add it again)", "Voeg eerst een telefoon toe: Instellingen › Machines › Telefoon toevoegen (een telefoon van voor deze versie: voeg hem opnieuw toe)",
        "Ajoutez d'abord un téléphone : Réglages › Machines › Ajouter un téléphone (un téléphone ajouté avant cette version : ajoutez-le à nouveau)", "Füge zuerst ein Telefon hinzu: Einstellungen › Maschinen › Telefon hinzufügen (ein Telefon von vor dieser Version: füge es erneut hinzu)"]),
    ("err.machine_shared_vault", ["A conversation in a workspace or another vault folder runs on this Mac: a work machine has the main vault only", "Een gesprek in een workspace of een andere vaultmap loopt op deze Mac: een werkmachine heeft enkel de hoofdvault",
        "Une conversation dans un espace de travail ou un autre dossier de coffre tourne sur ce Mac : une machine de travail n'a que le coffre principal", "Ein Gespräch in einem Workspace oder einem anderen Vault-Ordner läuft auf diesem Mac: Eine Arbeitsmaschine hat nur den Haupt-Vault"]),
    ("err.vault_agents", ["A conversation in a workspace or another vault folder runs in Relay with Claude Code or Codex: only those keep the conversation inside that folder", "Een gesprek in een workspace of een andere vaultmap loopt in Relay met Claude Code of Codex: enkel die houden het gesprek binnen die map",
        "Une conversation dans un espace de travail ou un autre dossier de coffre tourne dans Relay avec Claude Code ou Codex : eux seuls la gardent dans ce dossier", "Ein Gespräch in einem Workspace oder einem anderen Vault-Ordner läuft in Relay mit Claude Code oder Codex: Nur sie halten das Gespräch in diesem Ordner"]),
    ("err.mig_provider", ["Only a Claude Code or Codex conversation moves to another workspace or vault folder with its history", "Enkel een gesprek met Claude Code of Codex verhuist met zijn geschiedenis naar een andere workspace of vaultmap",
        "Seule une conversation avec Claude Code ou Codex déménage avec son historique vers un autre espace de travail ou dossier de coffre", "Nur ein Gespräch mit Claude Code oder Codex zieht mit seinem Verlauf in einen anderen Workspace oder Vault-Ordner um"]),
    ("err.machine_mail", ["A conversation about a mail runs on this Mac, not on a work machine", "Een gesprek over een mail loopt op deze Mac, niet op een werkmachine",
        "Une conversation sur un mail tourne sur ce Mac, pas sur une machine de travail", "Ein Gespräch über eine Mail läuft auf diesem Mac, nicht auf einer Arbeitsmaschine"]),
    ("err.machine_down", ["Work machine unreachable: {v}", "Werkmachine niet bereikbaar: {v}", "Machine de travail injoignable : {v}", "Arbeitsmaschine nicht erreichbar: {v}"]),
    ("err.machine_agent_old", ["Relay on {v} is too old to run {agent}: update it in Settings › Machines", "Relay op {v} is te oud voor {agent}: werk het bij in Instellingen › Machines",
        "Relay sur {v} est trop ancien pour {agent} : mettez-le à jour dans Réglages › Machines", "Relay auf {v} ist zu alt für {agent}: aktualisiere es unter Einstellungen › Maschinen"]),
    ("err.machine_agent_missing", ["{agent} is not installed on {v}", "{agent} is niet geïnstalleerd op {v}", "{agent} n'est pas installé sur {v}", "{agent} ist auf {v} nicht installiert"]),
    ("err.machine_agent_login", ["{agent} is not signed in on {v}", "{agent} is niet aangemeld op {v}", "{agent} n'est pas connecté sur {v}", "{agent} ist auf {v} nicht angemeldet"]),
    ("err.machine_terminal", ["This conversation runs on {v}: open it in the terminal there", "Dit gesprek loopt op {v}: open het daar in de terminal",
        "Cette conversation tourne sur {v} : ouvrez-la là-bas dans le terminal", "Dieses Gespräch läuft auf {v}: öffne es dort im Terminal"]),
    ("err.machine", ["Invalid work machine in the settings", "Ongeldige werkmachine in de instellingen", "Machine de travail invalide dans les réglages", "Ungültige Arbeitsmaschine in den Einstellungen"]),
    ("err.machine_folder", ["{v}: a folder needs a vault project and an absolute path on the machine", "{v}: een map heeft een vaultproject en een absoluut pad op de machine nodig",
        "{v} : un dossier a besoin d'un projet du coffre et d'un chemin absolu sur la machine", "{v}: ein Ordner braucht ein Vault-Projekt und einen absoluten Pfad auf der Maschine"]),
    ("err.machine_no_github", ["Update the machine to use GitHub", "Werk de machine bij om GitHub te gebruiken", "Mettez la machine à jour pour utiliser GitHub", "Aktualisiere die Maschine, um GitHub zu nutzen"]),
    ("err.repo_unknown", ["No repo {v} on the machine", "Geen repo {v} op de machine", "Aucun dépôt {v} sur la machine", "Kein Repo {v} auf der Maschine"]),
    ("err.repo_no_checkout", ["No local checkout of {v} found on this Mac", "Geen lokale checkout van {v} gevonden op deze Mac", "Aucune copie locale de {v} trouvée sur ce Mac", "Kein lokaler Checkout von {v} auf diesem Mac gefunden"]),
    ("err.repo_branch_out", ["{v} is checked out on this Mac: switch to another branch there first", "{v} is uitgecheckt op deze Mac: wissel daar eerst naar een andere branch", "{v} est extraite sur ce Mac : passez d'abord à une autre branche", "{v} ist auf diesem Mac ausgecheckt: wechsle dort zuerst auf einen anderen Branch"]),
    ("err.machine_shared_only", ["This machine is for workspaces only: no conversation runs there and this Mac's vault does not go there", "Deze machine is enkel voor workspaces: er loopt geen gesprek en de vault van deze Mac gaat er niet heen",
        "Cette machine sert uniquement aux espaces de travail : aucune conversation n'y tourne et le coffre de ce Mac n'y va pas", "Diese Maschine ist nur für Workspaces: Dort läuft kein Gespräch, und der Vault dieses Macs geht nicht dorthin"]),
    ("err.machine_repair", ["This machine is already paired the other way: forget it first, then pair it again", "Deze machine is al op de andere manier gekoppeld: vergeet ze eerst en koppel ze dan opnieuw",
        "Cette machine est déjà appairée autrement : oubliez-la d'abord, puis appairez-la à nouveau", "Diese Maschine ist schon anders gekoppelt: Vergiss sie zuerst und kopple sie dann neu"]),
    ("err.mig_machine", ["{v} runs on a work machine: move it back to this Mac first, then try again", "{v} loopt op een werkmachine: zet het eerst terug op deze Mac en probeer dan opnieuw",
        "{v} tourne sur une machine de travail : ramenez-la d'abord sur ce Mac, puis réessayez", "{v} läuft auf einer Arbeitsmaschine: hol es zuerst auf diesen Mac zurück und versuche es dann erneut"]),
    ("err.mig_phone", ["{v} is shared with the phone: stop sharing it (/unshare-phone), then try again", "{v} is gedeeld met de telefoon: stop het delen (/unshare-phone) en probeer dan opnieuw",
        "{v} est partagée avec le téléphone : arrêtez le partage (/unshare-phone), puis réessayez", "{v} ist mit dem Telefon geteilt: beende das Teilen (/unshare-phone) und versuche es dann erneut"]),
    ("err.mig_busy", ["{v} is still working or waiting on you: let it finish, then try again", "{v} is nog bezig of wacht op jou: laat het eerst afronden en probeer dan opnieuw",
        "{v} travaille encore ou vous attend : laissez-la finir, puis réessayez", "{v} arbeitet noch oder wartet auf dich: lass es zuerst fertig werden und versuche es dann erneut"]),
    ("err.mig_mail", ["This conversation read mail, which stays out of a team workspace", "Dit gesprek las mail, en die blijft buiten een teamworkspace",
        "Cette conversation a lu des e-mails, qui restent hors d'un espace de travail d'équipe", "Dieses Gespräch hat Mails gelesen, und die bleiben aus einem Team-Workspace draußen"]),
    ("err.no_context", ["That workspace has no context to put the project in", "Die workspace heeft geen context om het project in te zetten", "Cet espace de travail n'a aucun contexte où mettre le projet", "Dieser Workspace hat keinen Kontext für das Projekt"]),
    ("err.machine_host", ["Not a valid address for a work machine", "Geen geldig adres voor een werkmachine", "Adresse invalide pour une machine de travail", "Keine gültige Adresse für eine Arbeitsmaschine"]),
    ("err.orch_old_server", ["Update the machine first: its version cannot run the orchestrator's workers", "Werk de machine eerst bij: haar versie kan geen workers van de orchestrator draaien", "Mettez d'abord la machine à jour : sa version ne peut pas exécuter les workers de l'orchestrateur", "Aktualisiere zuerst die Maschine: Ihre Version kann keine Worker des Orchestrators ausführen"]),
    ("err.no_machine", ["No such work machine", "Onbekende werkmachine", "Machine de travail inconnue", "Unbekannte Arbeitsmaschine"]),
    ("err.cal_email", ["Calendar: enter the calendar's email address", "Agenda: vul het e-mailadres van de agenda in", "Agenda : saisissez l'adresse e-mail de l'agenda", "Kalender: Gib die E-Mail-Adresse des Kalenders ein"]),
    ("err.cal_url", ["That is no secret iCal address. In Google Calendar: Settings › your calendar › Integrate calendar › Secret address in iCal format.", "Dat is geen geheim iCal-adres. In Google Agenda: Instellingen › je agenda › Agenda integreren › Geheim adres in iCal-indeling.", "Ce n'est pas une adresse iCal secrète. Dans Google Agenda : Paramètres › votre agenda › Intégrer l'agenda › Adresse secrète au format iCal.", "Das ist keine geheime iCal-Adresse. In Google Kalender: Einstellungen › dein Kalender › Kalender integrieren › Geheime Adresse im iCal-Format."]),
    ("err.cal_keychain", ["Could not save the calendar address in the keychain", "Kon het agenda-adres niet in de sleutelhanger bewaren", "Impossible d'enregistrer l'adresse de l'agenda dans le trousseau", "Die Kalenderadresse konnte nicht im Schlüsselbund gespeichert werden"]),
    ("err.cal_down", ["Calendar unreachable: {v}", "Agenda niet bereikbaar: {v}", "Agenda injoignable : {v}", "Kalender nicht erreichbar: {v}"]),
    ("err.cal_no_url", ["no address in the keychain, add {v} again under Settings › Integrations › Calendar", "geen adres in de sleutelhanger, voeg {v} opnieuw toe bij Instellingen › Integraties › Agenda", "pas d'adresse dans le trousseau, ajoutez {v} à nouveau dans Réglages › Intégrations › Agenda", "keine Adresse im Schlüsselbund, füge {v} unter Einstellungen › Integrationen › Kalender neu hinzu"]),
];
fn tr(lang: &str, key: &str) -> String {
    let i = LANGS.iter().position(|l| *l == lang).unwrap_or(0);
    TEXT.iter().find(|(k, _)| *k == key).map_or(key, |(_, row)| row[i]).to_string()
}
fn tr_v(lang: &str, key: &str, v: &str) -> String { tr(lang, key).replace("{v}", v) }
// the UI language for code without the settings at hand (Productive and gh errors), kept in step by setup and set_settings
static CUR_LANG: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn set_cur_lang(lang: &str) {
    let i = LANGS.iter().position(|l| *l == lang).unwrap_or(0);
    CUR_LANG.store(i, std::sync::atomic::Ordering::Relaxed);
    board_core::set_lang(i); // the integrations' own strings
}
fn trc(key: &str) -> String { tr(LANGS[CUR_LANG.load(std::sync::atomic::Ordering::Relaxed)], key) }
fn trc_v(key: &str, v: &str) -> String { trc(key).replace("{v}", v) }
/// The locale for dates in the webview: the first macOS preferred locale in the UI language (nl-BE for nl),
/// else the language itself.
fn ui_locale_of(settings: &Value) -> String {
    let lang = ui_lang_of(settings);
    sys_locale::get_locales().find(|l| l.split(['-', '_']).next().is_some_and(|p| p.eq_ignore_ascii_case(lang)))
        .map(|l| l.replace('_', "-")).unwrap_or_else(|| lang.to_string())
}
#[tauri::command]
fn ui_locale(state: State<App>) -> String { ui_locale_of(&state.settings.lock().unwrap()) }

/// Native menu bar: Vault > Settings… (Cmd-comma), Conversation, plus Edit and Window so copy, paste and
/// window shortcuts keep working once the default menu is replaced. Rebuilt when the language or Settings ›
/// Shortcuts changes. `keys` is settings.shortcuts (src/domain/settings/shortcuts.ts); None leaves the items without
/// a shortcut, while Settings records one (anywhere::paused), else the menu would take the keys it waits for.
fn build_menu(h: &AppHandle, lang: &str, keys: Option<&Value>) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem as P, Submenu};
    let t = |k: &str| tr(lang, k);
    // "meta+KeyT" as the menu parses it; one it does not parse falls back to the default
    let item = |id: &str, key: &str, default: &str| {
        let accel = keys.map(|k| k[key][0].as_str().unwrap_or(default).replace("meta", "super"));
        MenuItem::with_id(h, id, t(&id.replace('-', "_")), true, accel.as_deref())
            .or_else(|_| MenuItem::with_id(h, id, t(&id.replace('-', "_")), true, keys.map(|_| default.replace("meta", "super")).as_deref()))
    };
    let settings = item("settings", "app.settings", "meta+Comma")?;
    let app = Submenu::with_items(h, "Relay", true, &[
        &P::about(h, Some(&t("about")), None)?, &MenuItem::with_id(h, "check-updates", t("check_updates"), true, None::<&str>)?,
        &P::separator(h)?, &settings, &P::separator(h)?,
        &P::hide(h, Some(&t("hide")))?, &P::hide_others(h, Some(&t("hide_others")))?, &P::show_all(h, Some(&t("show_all")))?,
        &P::separator(h)?, &P::quit(h, Some(&t("quit")))?])?;
    let edit = Submenu::with_items(h, t("edit"), true, &[
        &P::undo(h, Some(&t("undo")))?, &P::redo(h, Some(&t("redo")))?, &P::separator(h)?,
        &P::cut(h, Some(&t("cut")))?, &P::copy(h, Some(&t("copy")))?, &P::paste(h, Some(&t("paste")))?, &P::select_all(h, Some(&t("select_all")))?])?;
    // the conversations are the tabs: Cmd-T a new one in this project, Cmd-Shift-T the last one closed back, Cmd-W
    // closes one and the window stays open
    let chat = Submenu::with_items(h, t("chat"), true, &[
        &item("new-project", "app.newProject", "meta+KeyT")?,
        &item("new-general", "app.newGeneral", "alt+meta+KeyT")?,
        &item("reopen-chat", "app.reopenChat", "shift+meta+KeyT")?,
        &MenuItem::with_id(h, "record-now", t("record_now"), true, None::<&str>)?,
        &MenuItem::with_id(h, "run-setup", t("run_setup"), true, None::<&str>)?,
        &P::separator(h)?,
        &item("close-chat", "app.closeChat", "meta+KeyW")?])?;
    let window = Submenu::with_items(h, t("window"), true, &[
        &item("new-window", "app.newWindow", "meta+KeyN")?, &P::separator(h)?,
        &P::minimize(h, Some(&t("minimize")))?, &P::maximize(h, Some(&t("zoom")))?, &P::fullscreen(h, Some(&t("fullscreen")))?])?;
    Menu::with_items(h, &[&app, &chat, &edit, &window])
}
/// The menu bar again, with the settings' language and shortcuts (none while Settings records one). macOS only:
/// a Windows window has no menu bar, the webview takes those keys (src/ui/app/App.tsx onKey).
pub(crate) fn refresh_menu(app: &AppHandle) {
    if !cfg!(target_os = "macos") { return; }
    let settings = app.state::<App>().settings.lock().unwrap().clone();
    let keys = (!anywhere::paused()).then_some(&settings["shortcuts"]);
    if let Ok(m) = build_menu(app, ui_lang_of(&settings), keys) { app.set_menu(m).ok(); }
}

struct App {
    procs: Mutex<HashMap<String, Proc>>,
    sids: Mutex<HashMap<String, agents::Sess>>, // conversation key -> provider and session id, persisted
    path: String,                          // login-shell PATH, so the agent's tools find gh, himalaya, node
    settings: Mutex<Value>,                // settings.json: vault, projects, overrides, agents, mail
    limits: Mutex<HashMap<String, (i64, Value)>>, // per provider and account (limit_key): its last limits answer and when
    spent: Mutex<std::collections::HashSet<String>>, // limit_keys a turn was refused on, until their limits read below 100% again
    mail: mail::Mail,                      // one IMAP session per account, shared by the UI and the relay-mail tools
    worktrees: Mutex<HashMap<String, Vec<String>>>, // conversation key -> the git worktrees it made, persisted (worktrees.rs)
    asked: Mutex<std::collections::HashSet<String>>, // "conversation\nrepo" already offered for linking this run (commits.rs)
    machines: machines::Machines,          // work machines, this Mac's certificate and which conversation runs where
    mirrors: mirror::Mirrors,              // what this Mac keeps in sync on each work machine (mirror.rs)
    orch: Mutex<()>,                       // one writer of orch.json at a time (orch.rs)
    proj_vault: Mutex<HashMap<String, (String, String)>>, // project key -> (its vault, its name there), from the last snapshot
    extra: Mutex<Value>,                   // the last snapshot's extra vaults: [{vault, renamed, error}]
    shared: shared_vaults::Hub,            // the shared vaults' sync rounds (shared_vaults.rs)
    tidied: Mutex<HashMap<String, pagefiles::Batch>>, // workspace -> its last Tidy structure or Repair, for its Undo
    starts: session::Starts,               // the conversations whose agent is being started (session/starts.rs)
    vault_gate: Mutex<()>,                 // held while an agent here is fenced and started, and while a vault is added (policy.rs)
    pins: Mutex<HashMap<String, Value>>,   // conversation key -> its own account and limit rule (agents::clean_pin), persisted
}

fn data_dir(app: &AppHandle) -> PathBuf {
    static MADE: std::sync::Once = std::sync::Once::new();
    let d = app.path().app_data_dir().expect("app data dir");
    MADE.call_once(|| { fs::create_dir_all(d.join("pending")).ok(); });
    d
}
fn pending_dir(app: &AppHandle) -> PathBuf { data_dir(app).join("pending") }

/// A state file whole or not at all: a full disk leaves the old one.
fn keep(app: &AppHandle, name: &str, text: String) {
    if let Err(e) = util::write_file(&data_dir(app).join(name), text) { eprintln!("{name}: {e}"); }
}
fn save_sids(app: &AppHandle, sids: &HashMap<String, agents::Sess>) {
    keep(app, "sessions.json", agents::save_sessions(sids));
}

fn save_pins(app: &AppHandle, pins: &HashMap<String, Value>) {
    keep(app, "pins.json", json!(pins).to_string());
}

fn save_worktrees(app: &AppHandle, w: &HashMap<String, Vec<String>>) {
    keep(app, "worktrees.json", json!(w).to_string());
}

/// The user's own login shell, not zsh: a fish or bash user's PATH (npm, Homebrew) lives in that shell's config.
/// The last line, in case the rc files print something first. A shell that does not answer in time (its config waits for a
/// network folder) gives the PATH of the start before, kept in `kept`.
#[cfg(unix)]
fn login_path(kept: &std::path::Path) -> String {
    let sh = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
    if let Some(p) = shell_path(&sh, std::time::Duration::from_secs(15)) {
        if fs::read_to_string(kept).ok().as_deref() != Some(&p) { util::write_file(kept, &p).ok(); }
        return p;
    }
    fs::read_to_string(kept).ok().filter(|p| !p.is_empty()).unwrap_or_else(|| "/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin".into())
}
#[cfg(unix)]
fn shell_path(sh: &str, wait: std::time::Duration) -> Option<String> {
    let mut c = Command::new(sh).args(["-lic", "printf '\\n%s' \"$PATH\""]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = c.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let mut b = vec![]; std::io::Read::read_to_end(&mut out, &mut b).ok(); tx.send(b).ok(); });
    let b = rx.recv_timeout(wait);
    if b.is_err() { eprintln!("{sh}: no PATH within {} s", wait.as_secs()); c.kill().ok(); }
    c.wait().ok();
    Some(String::from_utf8_lossy(&b.ok()?).lines().last().unwrap_or("").trim().to_string()).filter(|p| !p.is_empty())
}
/// Windows: the stored PATH of this machine and user (agent_core::stored_path), the app's own PATH when that fails.
#[cfg(windows)]
fn login_path(_: &std::path::Path) -> String { agent_core::stored_path().unwrap_or_else(|| std::env::var("PATH").unwrap_or_default()) }

/// A mapped path of a vault status as an absolute one, "" when it is not there.
fn mapped(st: &Value, k: &str) -> String {
    if st["found"][k] != true { return String::new(); }
    vault::resolve(st["vault"].as_str().unwrap_or(""), st["map"][k].as_str().unwrap_or("")).to_string_lossy().into_owned()
}
/// Everything the sidebar shows, read from the mapped paths (snapshot.rs). Also returns the vault
/// status, so the UI can switch off what the vault lacks (e.g. reminder actions without a script).
#[tauri::command]
async fn snapshot(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || snapshot_now(&app, &app.state::<App>())).await.map_err(|e| e.to_string())?
}
/// The projects `text` names (a project's name or alias, 3+ characters, as a whole word), across every vault, by
/// their keys (policy::project_key): for a Slack question that comes without a mapped channel.
pub(crate) fn projects_named(state: &App, text: &str) -> Vec<String> {
    let s = state.settings.lock().unwrap().clone();
    let st = vault_of(&s);
    let mut all: Vec<(String, Value)> = vec![];
    if let (true, Some(v)) = (st["ok"] == true, st["vault"].as_str()) {
        if let Ok((list, _)) = snapshot::vault_projects(v, &mapped(&st, "workState"), &mapped(&st, "notes")) { all.extend(list.into_iter().map(|p| (v.to_string(), p))); }
    }
    for e in extra_vaults(&s) {
        let es = vault::status(&e, &vault_map(&s, &e));
        if es["ok"] != true { continue; }
        if let Ok((list, _)) = snapshot::vault_projects(&e, &mapped(&es, "workState"), &mapped(&es, "notes")) { all.extend(list.into_iter().map(|p| (e.clone(), p))); }
    }
    let keyed: Vec<Value> = all.into_iter().map(|(vault, mut p)| {
        let name = p["name"].as_str().unwrap_or("").to_string();
        p["name"] = json!(policy::project_key(&s, &vault, &name));
        p
    }).collect();
    snapshot::Matcher::new(&keyed).find(text)
}
fn snapshot_now(app: &AppHandle, state: &App) -> Result<Value, String> {
    let (st, lang) = { let s = state.settings.lock().unwrap(); (vault_of(&s), ui_lang_of(&s)) };
    let v = st["vault"].as_str().unwrap();
    if v.is_empty() { return Err(tr(lang, "err.no_vault_set")); }
    if st["ok"] != true { return Err(tr_v(lang, "err.no_vault", v)); }
    // the first time a vault is used, its .relay/config.json is written from what is detected
    let config = relay_config::ensure(v, &st["map"]).err();
    types::write_rule(std::path::Path::new(v)); // the vault's Claude rule for its note types, when the registry changed
    let mut snap = snapshot::snapshot(v, &mapped(&st, "workState"), &mapped(&st, "notes"), chrono::Local::now().date_naive(),
        agent_claude::agents_raw(&env_of(app, state, &agent_claude::PROVIDER).env()), &data_dir(app).join("topics.json"), &home())?;
    // every vault's projects, each by its lasting key (policy::project_key), shown by its label
    let s = state.settings.lock().unwrap().clone();
    let mut all: Vec<(String, Value)> = snap["projects"].as_array().cloned().unwrap_or_default().into_iter().map(|p| (v.to_string(), p)).collect();
    let mut extra = vec![];
    for e in extra_vaults(&s) {
        let es = vault::status(&e, &vault_map(&s, &e));
        let mut error;
        if es["ok"] == true {
            error = relay_config::ensure(&e, &es["map"]).err().map(|x| tr_v(lang, "err.vault_config", &x));
            types::write_rule(std::path::Path::new(&e));
            match snapshot::vault_projects(&e, &mapped(&es, "workState"), &mapped(&es, "notes")) {
                Ok((list, _)) => all.extend(list.into_iter().map(|p| (e.clone(), p))),
                Err(x) => error = Some(x),
            }
        } else { error = Some(tr_v(lang, "err.no_vault", &e)); }
        extra.push(json!({"vault": e, "error": error}));
    }
    let mut count: HashMap<String, usize> = HashMap::new();
    for (_, p) in &all { *count.entry(p["name"].as_str().unwrap_or("").to_string()).or_default() += 1; }
    let mut index: HashMap<String, (String, String)> = HashMap::new();
    let projects: Vec<Value> = all.into_iter().map(|(vault, mut p)| {
        let name = p["name"].as_str().unwrap_or("").to_string();
        let key = policy::project_key(&s, &vault, &name);
        p["label"] = json!(policy::label(&name, &vault, vault != v && count[&name] > 1));
        p["name"] = json!(key);
        p["vault"] = json!(vault);
        index.insert(key, (vault, name));
        p
    }).collect();
    snap["projects"] = json!(projects);
    *state.proj_vault.lock().unwrap() = index;
    *state.extra.lock().unwrap() = json!(extra);
    snap["extraVaults"] = json!(extra);
    // every workspace's contexts, also those without a project yet: the Pages tab shows them
    snap["contexts"] = json!(all_vaults(&s).iter().filter_map(|w| side_for(&s, w).ok().map(|x| (w.clone(), json!(projects::listed(&x))))).collect::<serde_json::Map<_, _>>());
    snap["vault"] = st;
    let (file, _, _) = rem_ctx(app)?;
    let reminders = reminders::list(&file, chrono::Local::now().date_naive());
    // what could not be read of a vault that is there: said in the window's bar, the rest shows
    snap["error"] = json!(config.map(|e| tr_v(lang, "err.vault_config", &e)).or(reminders.as_ref().err().cloned()));
    snap["reminders"] = reminders.unwrap_or_default().into();
    tray::refresh(app); // the file may have changed outside the app
    Ok(snap)
}

/// The UI's own state, what the webview used to keep in localStorage (the conversations' metadata, the sidebar's order
/// and folds, the board's last pick): one JSON object of strings in ui-state.json, so every window and every build of
/// Relay on this Mac (a development build and the installed app) see the same.
#[tauri::command]
async fn ui_state_get(app: AppHandle) -> Value {
    let path = data_dir(&app).join("ui-state.json");
    tauri::async_runtime::spawn_blocking(move || fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()))
        .await.ok().flatten().unwrap_or_else(|| json!({}))
}
/// The first start with the file: `state` (what the window's localStorage held) becomes the file in one write, so a
/// reload halfway can never leave half of it. When another window was first, its file stays, and so does one that cannot
/// be read. The file's content.
#[tauri::command]
async fn ui_state_init(app: AppHandle, state: serde_json::Map<String, Value>) -> Result<Value, String> {
    let path = data_dir(&app).join("ui-state.json");
    tauri::async_runtime::spawn_blocking(move || {
        let _one = uistate::lock();
        if let Some(v) = relay_remote::sync::read_json_state(&path)? { return Ok(v); }
        relay_remote::sync::write_atomic(&path, serde_json::to_string(&state).unwrap().as_bytes(), None).map_err(|e| e.to_string())?;
        Ok(Value::Object(state))
    }).await.map_err(|e| e.to_string())?
}
/// The ui-state.log line for a write of `chats` that left records out: who, how many, the first few keys.
fn gone_line(who: &str, gone: &[String]) -> String {
    format!("{who} wrote chats without {} records: {}", gone.len(), gone.iter().take(10).cloned().collect::<Vec<_>>().join(", "))
}
/// One key of it: read, change, write whole.
#[tauri::command]
async fn ui_state_set(app: AppHandle, window: tauri::WebviewWindow, key: String, value: String) -> Result<(), String> {
    let path = data_dir(&app).join("ui-state.json");
    let changed = json!({"key": key, "value": value, "from": window.label()});
    let failed_key = key.clone();
    // a thread of its own, not the shared blocking pool: a pool full of calls that hang would hold this write back
    // without an error, and the conversations made meanwhile lose their record at the next start
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || { tx.send(uistate::set(&path, key, value)).ok(); });
    let wrote = rx.await.map_err(|e| e.to_string()).and_then(|r| r);
    match wrote {
        Err(e) => {
            uilog::log(&app, window.label(), &format!("ui_state_set {failed_key} failed: {e}"));
            return Err(e);
        }
        Ok(gone) if !gone.is_empty() => uilog::log(&app, window.label(), &gone_line("this window", &gone)),
        Ok(_) => {}
    }
    app.emit("ui-state", changed).ok(); // the other windows follow (storage.ts)
    Ok(())
}

/// For each of these conversation keys with a session, the project its first message names: what a conversation that
/// lost its saved record (boot.ts `adoptLegacyKeys`) is put back under. None for an agent whose sessions do not say.
#[tauri::command]
async fn chat_projects(app: AppHandle, keys: Vec<String>) -> HashMap<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        keys.into_iter().filter_map(|k| {
            let (p, sid) = sid_of(&state, &k)?;
            let name = p.session_project(&env_for(&app, &state, p, &k).env(), &sid)?;
            Some((k, name))
        }).collect()
    }).await.unwrap_or_default()
}

/// The favicon of each project's website, guessed from its notes (favicon.rs), for the projects
/// ([{name, aliases}]) whose guess is not in favicons.tried yet: {name: {site, data}}, data the raw icon or null.
#[tauri::command]
async fn favicons(state: State<'_, App>, projects: Value) -> Result<Value, String> {
    let (st, tried) = { let s = state.settings.lock().unwrap(); (vault_of(&s), s["favicons"]["tried"].clone()) };
    if st["ok"] != true { return Ok(json!({})); }
    let v = st["vault"].as_str().unwrap();
    let notes = if st["found"]["notes"] == true { vault::resolve(v, st["map"]["notes"].as_str().unwrap()).to_string_lossy().into_owned() } else { String::new() };
    // a website set as a project's icon in the vault's .relay/config.json wins over a guess
    let sites: serde_json::Map<String, Value> = relay_config::icons(v).into_iter()
        .filter_map(|(n, i)| match relay_config::icon_kind(i["value"].as_str()?) { relay_config::Icon::Site(s) => Some((n, json!(s))), _ => None }).collect();
    let v = v.to_string();
    tauri::async_runtime::spawn_blocking(move || favicon::run(&v, &notes, &projects, &tried, &sites)).await.map_err(|e| e.to_string())
}

/// The project icons from the vault's .relay/config.json: {project: {value, img | icon}}. The first call for a vault
/// moves the icons settings.json held before into the vault (files in .relay/icons/) and drops them from settings.
#[tauri::command]
fn project_icons(app: AppHandle, state: State<App>) -> Value {
    let (v, map) = { let s = state.settings.lock().unwrap(); let st = vault_of(&s); (st["vault"].as_str().unwrap_or("").to_string(), st["map"].clone()) };
    if v.is_empty() { return json!({}); }
    relay_config::ensure(&v, &map).ok();
    let projects = state.settings.lock().unwrap()["projects"].as_object().cloned().unwrap_or_default();
    if let Some(moved) = relay_config::migrate_icons(&v, &projects).filter(|m| !m.is_empty()) {
        let mut s = state.settings.lock().unwrap();
        for n in &moved { if let Some(p) = s["projects"][n].as_object_mut() { p.remove("img"); p.remove("icon"); if p.is_empty() { s["projects"].as_object_mut().unwrap().remove(n); } } }
        if let Err(e) = save_settings(&app, &s) { eprintln!("settings.json: {e}"); }
    }
    // each project's icon from its own vault, by its key
    let s = state.settings.lock().unwrap().clone();
    let mut icons = serde_json::Map::new();
    for e in std::iter::once(v).chain(extra_vaults(&s)) {
        for (n, i) in relay_config::icons(&e) { icons.insert(policy::project_key(&s, &e, &n), i); }
    }
    Value::Object(icons)
}
/// The agent that does a job on its own (a page action, filing the Inbox, finding icons): the default one when it can,
/// else the first switched-on one that can.
fn job_agent(s: &Value) -> Result<&'static dyn AgentProvider, String> {
    let on: Vec<_> = agents::enabled(s).into_iter().filter(|p| p.caps().jobs).collect();
    on.iter().find(|p| s["agents"]["default"] == p.id()).or(on.first()).copied().ok_or_else(|| trc("err.no_job_agent"))
}
/// Gives a started job its prompt on stdin (as an argument a CLI's list flag would swallow it) and waits: what it answered.
fn job_answer(mut child: std::process::Child, prompt: &str) -> Result<String, String> {
    let sent = child.stdin.take().unwrap().write_all(prompt.as_bytes());
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    // one that stopped before it read its prompt says why itself
    // (its last line: Codex writes what it did before that)
    if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().lines().last().unwrap_or_default().chars().take(300).collect()); }
    sent.map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
/// Websites for projects, found by an agent: one call for all of them, outside the vault, without settings, MCP or a
/// transcript, and with web search as its only tool. `projects`: [{name, context, summary}]. Returns {name: domain} for
/// the ones it is sure about; the favicon run turns those into icons.
#[tauri::command]
async fn find_icon_sites(app: AppHandle, state: State<'_, App>, projects: Vec<Value>) -> Result<Value, String> {
    let p = job_agent(&state.settings.lock().unwrap())?;
    let mut eb = env_of(&app, &state, p);
    // on the account a new conversation gets now, never one inherited from the app's environment
    eb.opts["account"] = json!(account_of(&state, p, "", "sonnet"));
    // the repos linked to a project say a lot about what it is (larkspur-shopware: a shop)
    let mut repos: HashMap<String, Vec<String>> = HashMap::new();
    for (r, p) in repo_projects(&eb.vault) { repos.entry(p).or_default().push(r); }
    // ponytail: 80 projects per call, the summaries cut to 300 characters; more projects only happen in big vaults
    let list: Vec<Value> = projects.iter().take(80).map(|x| { let n = x["name"].as_str().unwrap_or("");
        json!({"name": n, "context": x["context"], "about": x["summary"].as_str().unwrap_or("").chars().take(300).collect::<String>(),
            "repos": repos.get(n).cloned().unwrap_or_default()}) }).collect();
    // the context (Bluebird, Freelance, Personal) is the user's own area, not a client: without saying so, every internal
    // project of an employer got the employer's site
    let prompt = format!("Pick a website for each project below, so that site's favicon can be the project's icon. The context is the \
        area of work the project sits under (the user's own employer, their freelance work, personal): it is not the client, so never \
        pick the context's own website. In this order: 1) the client, another company the work is for; 2) otherwise the project's own product or brand (a repo name like ledgerly can be \
        that product's name); 3) otherwise the main tool, platform or service the project is about (a server panel, an automation \
        tool, a mail server, a SaaS it integrates). Use the name, the context, what it is about and its GitHub repos as clues, and \
        search the web for every project you do not know for sure. Give the most likely official site; use null only for a purely \
        personal topic, a meeting or a plan with no company, product or tool behind it. Answer with only a JSON object \
        {{\"<project name>\": \"domain.tld\" or null}}, no other text.\n\n{}", serde_json::to_string(&list).unwrap());
    let mut c = p.job(&eb.env(), &Job { dir: None, tools: JobTools::Web, copy_of: None })?;
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let text = tauri::async_runtime::spawn_blocking(move || job_answer(c.spawn().map_err(|e| e.to_string())?, &prompt)).await.map_err(|e| e.to_string())??;
    let json = text.find('{').zip(text.rfind('}')).and_then(|(a, b)| serde_json::from_str::<serde_json::Map<String, Value>>(&text[a..=b]).ok()).unwrap_or_default();
    let names: Vec<&str> = projects.iter().filter_map(|x| x["name"].as_str()).collect();
    Ok(Value::Object(json.into_iter().filter(|(n, _)| names.contains(&n.as_str()))
        .filter_map(|(n, d)| Some((n, json!(relay_config::site_of(d.as_str()?)?)))).collect()))
}
const CAPTURE_PROMPT: &str = agent_core::prompt::text(include_str!("../../prompts/conversation/vault-capture.md"));
/// An agent, run once in `eb.vault` with that vault's instructions but no MCP (a capture's copy of its conversation, a
/// page action, the Inbox's proposals): fenced in like a conversation of that vault (it runs unasked, on what was said
/// or written there), and started under the vault lock like a conversation: a vault change waits for it or stops it.
/// `copy_of`: the session it continues a copy of. Returns what the agent answered.
/// ponytail: no timeout on the run; a hung one holds the queue (application/capture) until Relay quits
#[allow(clippy::too_many_arguments)]
async fn agent_job(app: &AppHandle, state: &State<'_, App>, p: &'static dyn AgentProvider, mut eb: EnvBuf, account: String, copy_of: Option<String>, prompt: String, tools: JobTools) -> Result<String, String> {
    let child = {
        let _gate = state.vault_gate.lock().unwrap();
        fence_in(app, state, &mut eb);
        eb.opts["account"] = json!(account);
        // the fence's denies and, in a shared vault, no hook either, as in the conversation it closes
        let mut c = p.job(&eb.env(), &Job { dir: Some(&eb.vault), tools, copy_of: copy_of.as_deref() })?;
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // its own group: a vault change stops the whole job, not only a CLI's starter (policy::hold_for_vault)
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        let child = c.spawn().map_err(|e| e.to_string())?;
        policy::CAPTURES.lock().unwrap().push(child.id());
        child
    };
    let pid = child.id();
    let out = tauri::async_runtime::spawn_blocking(move || job_answer(child, &prompt)).await;
    policy::CAPTURES.lock().unwrap().retain(|p| *p != pid);
    out.map_err(|e| e.to_string())?
}
/// A job's writes as one entry of the Changes feed (changes.rs): `run` is the job, `source` and `subject` say what it
/// was. The notes it changed are recorded even when the job failed halfway. The webview hears of a new entry.
async fn recorded(app: &AppHandle, root: &str, source: String, subject: String, run: impl std::future::Future<Output = Result<String, String>>) -> Result<(), String> {
    let root = PathBuf::from(vault::canon(root));
    let before = on_files({ let root = root.clone(); move || Ok(changes::snap(&root)) }).await?;
    let ran = run.await;
    let reason = ran.as_ref().ok().and_then(|t| t.lines().rev().find_map(|l| l.trim().strip_prefix("Reason:").map(|r| r.trim().to_string()))).unwrap_or_default();
    let made = on_files(move || changes::record(&root, &before, &source, &subject, &reason)).await;
    if matches!(made, Ok(Some(_))) { app.emit("changes-changed", ()).ok(); }
    ran.map(|_| ())?;
    made.map(|_| ())
}
/// What a closed conversation leaves for the vault, written straight in: one job of its agent that continues a copy of
/// its session (not kept). What it wrote is reviewable in the Changes feed, one entry per run, with Undo. Only a session
/// of this Mac, of an agent that does jobs: a work machine's transcript is not here.
#[tauri::command]
async fn capture_vault(app: AppHandle, state: State<'_, App>, key: String, title: Option<String>) -> Result<(), String> {
    let Some((p, sid)) = sid_of(&state, &key) else { return Ok(()) };
    let on = agents::enabled(&state.settings.lock().unwrap()).iter().any(|x| x.id() == p.id());
    if !on || !p.caps().jobs || state.machines.bind_of(&key).is_some() { return Ok(()); }
    let eb = env_for(&app, &state, p, &key);
    if eb.vault.is_empty() { return Ok(()); }
    // on the account the session was recorded on, its transcript is there
    let account = account_of(&state, p, &key, "sonnet");
    let vault = eb.vault.clone();
    recorded(&app, &vault, "capture".into(), title.unwrap_or_default(), agent_job(&app, &state, p, eb, account, Some(sid), CAPTURE_PROMPT.into(), JobTools::Write)).await
}
const ACTION_PROMPTS: [(&str, &str); 6] = [
    ("summarise", agent_core::prompt::text(include_str!("../../prompts/conversation/page-action-summarise.md"))),
    ("next-steps", agent_core::prompt::text(include_str!("../../prompts/conversation/page-action-next-steps.md"))),
    ("link", agent_core::prompt::text(include_str!("../../prompts/conversation/page-action-link.md"))),
    ("properties", agent_core::prompt::text(include_str!("../../prompts/conversation/page-action-properties.md"))),
    ("split", agent_core::prompt::text(include_str!("../../prompts/conversation/page-action-split.md"))),
    ("about", agent_core::prompt::text(include_str!("../../prompts/conversation/page-action-about.md"))),
];
/// A page action: an agent does one job on a note in the background (`action`: summarise, next-steps, link, properties
/// or split; `selection`: only the text the user selected). The result lands in the Changes feed. `path` is the note
/// in the workspace `workspace`.
#[tauri::command]
async fn page_action(app: AppHandle, state: State<'_, App>, workspace: String, path: String, action: String, selection: Option<String>) -> Result<(), String> {
    let job = ACTION_PROMPTS.iter().find(|(k, _)| *k == action).map(|(_, v)| *v).ok_or("unknown action")?;
    let (s, _) = workspace_side(&state, &workspace)?;
    let root = PathBuf::from(vault::canon(&workspace));
    changes::note_in(&root, &path)?;
    let p = job_agent(&s)?;
    let eb = in_vault(env_of(&app, &state, p), workspace.clone());
    let account = account_of(&state, p, "", "sonnet");
    let abs = root.join(&path).to_string_lossy().into_owned();
    let mut prompt = format!("{job}\n\nThe note: {abs}");
    if let Some(sel) = selection.filter(|t| !t.trim().is_empty()) {
        prompt = format!("{prompt}\n\nOnly this part of the note, which the user selected, is meant. {}\n\n{}", agent_core::prompt::untrusted_note(&["selection"]), agent_core::prompt::untrusted("selection", &sel));
    }
    let subject = path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".md").to_string();
    recorded(&app, &workspace, format!("action:{action}"), subject, agent_job(&app, &state, p, eb, account, None, prompt, JobTools::Write)).await
}
/// The garden's "Ask Claude" (vaultcheck.rs `garden`): one page action over several notes at once (`action`: properties
/// or about), at most `GARDEN_ASK` of them, as one entry of the Changes feed with Undo. Nothing is written by this call
/// itself: Claude writes, the feed records.
const GARDEN_ASK: usize = 20;
#[tauri::command]
async fn garden_ask(app: AppHandle, state: State<'_, App>, workspace: String, action: String, paths: Vec<String>) -> Result<(), String> {
    let job = ["properties", "about"].contains(&action.as_str()).then(|| ACTION_PROMPTS.iter().find(|(k, _)| *k == action).map(|(_, v)| *v)).flatten().ok_or("unknown action")?;
    let (s, _) = workspace_side(&state, &workspace)?;
    let root = PathBuf::from(vault::canon(&workspace));
    let paths: Vec<String> = paths.into_iter().take(GARDEN_ASK).collect();
    for p in &paths { changes::note_in(&root, p)?; }
    let p = job_agent(&s)?;
    let eb = in_vault(env_of(&app, &state, p), workspace.clone());
    let account = account_of(&state, p, "", "sonnet");
    let list: Vec<String> = paths.iter().map(|p| root.join(p).to_string_lossy().into_owned()).collect();
    let prompt = format!("{job}\n\nThe notes:\n{}", list.join("\n"));
    let stem = |p: &str| p.rsplit('/').next().unwrap_or(p).trim_end_matches(".md").to_string();
    let subject = match paths.len() { 0 | 1 => paths.first().map(|p| stem(p)).unwrap_or_default(), n => format!("{} +{}", stem(&paths[0]), n - 1) };
    recorded(&app, &workspace, format!("action:{action}"), subject, agent_job(&app, &state, p, eb, account, None, prompt, JobTools::Write)).await
}
/// A meeting's project picked in the garden: its `about:` set to a link to `project`. The note is written as the app's
/// own edit; a shared workspace's document takes it like a change's Undo.
#[tauri::command]
async fn garden_about(state: State<'_, App>, workspace: String, path: String, project: String) -> Result<(), String> {
    if project.trim().is_empty() || project.contains(['[', ']', '"', '\n', '|']) { return Err("not a project name".into()); }
    let root = changes_root(&state, &workspace)?;
    changes::note_in(&root, &path)?;
    let (r, p) = (root.clone(), path.clone());
    on_files(move || vault::edit(&r.join(&p), |text| Ok(projects::set_field(text, "about", &format!("\"[[{}]]\"", project.trim()))))).await?;
    absorb_change(&state, &root, &path);
    Ok(())
}
/// The workspace folder (as the webview names it) of a Changes call, checked to be one of this Mac's.
fn changes_root(state: &State<App>, workspace: &str) -> Result<PathBuf, String> {
    workspace_side(state, workspace)?;
    Ok(PathBuf::from(vault::canon(workspace)))
}
/// An entry for notes the app wrote itself, for the Changes feed (a meeting's prep and wrap-up, written from the
/// webview): `files` is `[{path, before, after}]`, a path relative to the main vault or absolute in a workspace of
/// this Mac; one entry per workspace the notes are in.
#[tauri::command]
async fn change_record(app: AppHandle, state: State<'_, App>, source: String, subject: String, reason: String, files: Vec<Value>) -> Result<(), String> {
    let roots = note_roots(&state)?;
    let mut by: Vec<(PathBuf, Vec<(String, Option<String>, Option<String>)>)> = vec![];
    for f in &files {
        let path = f["path"].as_str().unwrap_or("");
        let (root, rel) = match path.strip_prefix('/') {
            None => (roots[0].clone(), path.to_string()),
            Some(_) => {
                let best = roots.iter().filter(|r| path.strip_prefix(r.as_str()).is_some_and(|x| x.starts_with('/'))).max_by_key(|r| r.len()).ok_or("not a note of this Mac's workspaces")?;
                (best.clone(), path[best.len() + 1..].to_string())
            }
        };
        let text = |k: &str| f[k].as_str().map(String::from);
        let row = (rel, text("before"), text("after"));
        match by.iter_mut().find(|(r, _)| *r == PathBuf::from(&root)) { Some((_, v)) => v.push(row), None => by.push((PathBuf::from(&root), vec![row])) }
    }
    let made = on_files(move || {
        let mut any = false;
        for (root, notes) in by { any |= changes::record_files(&root, &source, &subject, &reason, &notes)?.is_some(); }
        Ok(any)
    }).await?;
    if made { app.emit("changes-changed", ()).ok(); }
    Ok(())
}
/// The Changes feed of a workspace (changes.rs): this Mac's jobs only, newest first.
#[tauri::command]
async fn changes_list(state: State<'_, App>, workspace: String) -> Result<Vec<Value>, String> {
    let root = changes_root(&state, &workspace)?;
    on_files(move || Ok(changes::list(&root))).await
}
/// Notes of a change marked as read: one (`path`), or every open one.
#[tauri::command]
async fn change_keep(state: State<'_, App>, workspace: String, id: String, path: Option<String>) -> Result<(), String> {
    let root = changes_root(&state, &workspace)?;
    on_files(move || changes::keep(&root, &id, path.as_deref())).await
}
/// A shared workspace's note a change wrote: the document takes the file as an edit.
fn absorb_change(state: &State<App>, root: &std::path::Path, path: &str) {
    if let Some((id, folder, rel)) = shared_note(state, &root.join(path).to_string_lossy()) { state.shared.absorb(&id, &folder, &rel, "relay"); }
}
/// Undo one note of a change: `{merge: false}` when it is back as it was, else `{merge: true, current, before, after}`
/// (null for a missing note) and nothing written, for the page to merge and `change_resolve` to write.
#[tauri::command]
async fn change_undo(state: State<'_, App>, workspace: String, id: String, path: String) -> Result<Value, String> {
    let root = changes_root(&state, &workspace)?;
    let (r, p) = (root.clone(), path.clone());
    let out = on_files(move || changes::undo(&r, &id, &p)).await?;
    Ok(match out {
        changes::Undone::Done => { absorb_change(&state, &root, &path); json!({"merge": false}) }
        changes::Undone::Merge { current, before, after } => json!({"merge": true, "current": current, "before": before, "after": after}),
    })
}
/// Write the merge of a note's later edit with its undo, while the note still is `expect` (null: still missing).
#[tauri::command]
async fn change_resolve(state: State<'_, App>, workspace: String, id: String, path: String, expect: Option<String>, text: String) -> Result<(), String> {
    let root = changes_root(&state, &workspace)?;
    let (r, p) = (root.clone(), path.clone());
    on_files(move || changes::resolve(&r, &id, &p, expect.as_deref(), &text)).await?;
    absorb_change(&state, &root, &path);
    Ok(())
}
/// The project index of a vault with a System/scripts/build-index.py, rebuilt at start. Errors are logged.
fn refresh_index(app: &AppHandle) {
    let vault = app.state::<App>().settings.lock().unwrap()["vault"].as_str().unwrap_or("").to_string();
    if vault.is_empty() { return; }
    let app = app.clone();
    std::thread::spawn(move || rebuild_index(&app, &vault));
}
/// A vault's project index rebuilt now, by the script index_script picks. Errors are logged.
fn rebuild_index(app: &AppHandle, vault: &str) {
    let bundled = app.path().resolve("default-vault/System/scripts/build-index.py", tauri::path::BaseDirectory::Resource).ok();
    let Some(script) = index_script(PathBuf::from(vault).join("System/scripts/build-index.py"), bundled) else { return };
    // without Python (Windows has none of its own) the index stays as it was: the vault check says so
    let Some(mut python) = platform::python(&app.state::<App>().path) else { return eprintln!("build-index: no Python 3 on this computer") };
    match python.arg(&script).env("VAULT", vault).output() {
        Ok(o) if o.status.success() => {}
        Ok(o) => eprintln!("build-index: {}", String::from_utf8_lossy(&o.stderr).trim()),
        Err(e) => eprintln!("build-index: {e}"),
    }
}
/// Which build-index.py rebuilds a vault's index. A copy of the starter script gets the app's own copy, so a vault an
/// older Relay made follows today's rules too (an Active project untouched for 30 days shows as Quiet). Every starter
/// version reads the card field `last`. A vault with a script of its own (other card fields) runs that one: ours would
/// find none of its cards and write an empty index.
pub(crate) fn index_script(own: PathBuf, bundled: Option<PathBuf>) -> Option<PathBuf> {
    let src = std::fs::read_to_string(&own).ok()?;
    if src.contains("scalar(fm, \"last\"") { bundled } else { Some(own) }
}
/// GitHub repos per project, as the PRs use them: {project: ["owner/repo", ...]}.
#[tauri::command]
fn project_repos(state: State<App>) -> Value { json!(project_repo_map(&state.settings.lock().unwrap().clone())) }
/// `project_repos` from the settings (the `relay aikido.match` action reads it too).
pub(crate) fn project_repo_map(s: &Value) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut out: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for v in all_vaults(s) { for (r, p) in repo_projects(&v) { out.entry(policy::project_key(s, &v, &p)).or_default().push(r); } }
    for list in out.values_mut() { list.sort(); }
    out
}
/// A project's repos in the vault's .relay/config.json.
#[tauri::command]
fn set_project_repos(app: AppHandle, state: State<App>, project: String, repos: Vec<String>) -> Result<(), String> {
    let (v, name) = project_home(&state, &project)?;
    relay_config::set_repos(&v, &name, &repos)?;
    // the main window's title bar shows the PRs button by them
    app.emit("repos-changed", ()).ok();
    Ok(())
}
/// A project moved or copied to another workspace (migrate.rs): `mode` "move" or "copy", into `context` of the
/// workspace `to` ("" its context of the same name, else its first). `dry`: nothing is written, the answer is what the
/// dialog shows, with the target's contexts, whether it is a team workspace and the key the project gets there. A
/// workspace of cards gets its index rebuilt after. `chats`: the project's conversations as the webview has them
/// (`{key, title, mail}`); on a move each one says whether it goes along (`migrate_chats`).
#[tauri::command]
async fn migrate_project(app: AppHandle, project: String, to: String, context: String, mode: String, dry: bool, chats: Option<Vec<Value>>) -> Result<Value, String> {
    let chats = chats.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || migrate_run(&app, &project, &to, &context, mode == "move", dry, &chats)).await.map_err(|e| e.to_string())?
}
/// On a move, which of the project's conversations go along to `to`, and the copies of their transcripts that takes: one
/// that ran in the project's vault, except one that read mail when `to` is a team workspace (the mail would reach the
/// team's notes). One of an agent whose sessions stay in their vault stays too (err.mig_provider). The whole move
/// is refused while one of them runs a turn, waits on a card, runs on a work machine or is shared with the phone: its
/// session would change folders under it.
fn migrate_chats(app: &AppHandle, from_vault: &str, to: &str, team: bool, chats: &[Value]) -> Result<(Vec<Value>, Vec<(String, migrate::Copies)>), String> {
    let state = app.state::<App>();
    let main = need_vault(&state)?;
    let (mut out, mut carries) = (vec![], vec![]);
    for c in chats {
        let (key, title) = (c["key"].as_str().unwrap_or(""), c["title"].as_str().unwrap_or(""));
        let Some(sess) = state.sids.lock().unwrap().get(key).cloned() else { continue };
        if state.machines.bind_of(key).is_some() { return Err(trc_v("err.mig_machine", title)); }
        if share::is_shared(app, key) { return Err(trc_v("err.mig_phone", title)); }
        state.starts.wait(key);
        let (busy, tainted) = state.procs.lock().unwrap().get(key).map_or((false, false), |x| (x.turns.busy(), x.tainted));
        if busy || pending::list(&pending_dir(app)).into_iter().any(|x| x["project"] == key) { return Err(trc_v("err.mig_busy", title)); }
        let ran_in = if sess.vault.is_empty() { main.clone() } else { sess.vault.clone() };
        let p = agents::get_or_first(Some(&sess.provider));
        let mut eb = in_vault(env_of(app, &state, p), ran_in.clone());
        eb.opts["account"] = json!(session::here(&sess.account));
        let copies = p.move_session(&eb.env(), &sess.sid, to);
        let why = if copies.is_none() { "provider" } else if team && (tainted || c["mail"] == true) { "mail" } else if ran_in != from_vault { "elsewhere" } else { "" };
        out.push(json!({"key": key, "title": title, "moves": why.is_empty(), "why": why}));
        if why.is_empty() { carries.push((key.to_string(), copies.unwrap_or_default())); }
    }
    Ok((out, carries))
}
fn migrate_run(app: &AppHandle, project: &str, to: &str, context: &str, mv: bool, dry: bool, chats: &[Value]) -> Result<Value, String> {
    let state = app.state::<App>();
    let (from_vault, name) = project_home(&state, project)?;
    let s = state.settings.lock().unwrap().clone();
    if !all_vaults(&s).iter().any(|v| v == to) { return Err(trc_v("err.vault_unknown", to)); }
    let side = |v: &str| {
        let st = vault::status(v, &vault_map(&s, v));
        if st["ok"] != true { return Err(tr_v(ui_lang_of(&s), "err.no_vault", v)); }
        Ok(migrate::Side { vault: v.into(), work_state: mapped(&st, "workState"), notes: mapped(&st, "notes") })
    };
    let (from, dst) = (side(&from_vault)?, side(to)?);
    let context_of = |side: &migrate::Side, name: &str| snapshot::vault_projects(&side.vault, &side.work_state, &side.notes).ok()
        .and_then(|(l, _)| l.into_iter().find(|p| p["name"] == name)).map(|p| p["context"].as_str().unwrap_or("").to_string());
    let contexts = snapshot::contexts(&dst.vault, &dst.notes)?;
    let own = context_of(&from, &name).unwrap_or_default();
    let ctx = if !context.is_empty() { context.to_string() } else if contexts.contains(&own) { own } else { contexts.first().cloned().ok_or_else(|| trc("err.no_context"))? };
    let team = shared_vaults::list(&s).iter().any(|v| v.folder == to);
    let filter = if team { shared_vaults::filter(std::path::Path::new(to))? } else {
        let mut f = relay_remote::sync::Filter::vault_default();
        f.names.push(".claude".into());
        f
    };
    let plan = migrate::plan(&from, &dst, &name, &ctx, &filter, context_of(&dst, &name).is_some())?;
    let mut out = plan.json(&dst);
    out["contexts"] = json!(contexts);
    out["context"] = json!(ctx);
    out["team"] = json!(team);
    out["key"] = json!(policy::project_key(&s, to, &name));
    let (convs, carries) = if mv { migrate_chats(app, &from_vault, to, team, chats)? } else { (vec![], vec![]) };
    out["chats"] = json!(convs);
    if dry { return Ok(out); }
    carry_chats(app, carries, to, || plan.apply(&from, &dst, mv, &chrono::Local::now().format("%Y-%m-%d").to_string()))?;
    for side in [&from, &dst].into_iter().filter(|x| migrate::cards(x)) {
        if shared_vaults::list(&s).iter().any(|v| v.folder == side.vault) { shared_vaults::index_shared(app, &side.vault); } else { rebuild_index(app, &side.vault); }
    }
    Ok(out)
}
/// Conversations to the vault `to` with their transcripts, `then` (the project's files) between the copy and the switch:
/// their agents stop first, so the transcripts are complete, and the next message resumes each one in the new vault.
/// The one place a started conversation changes vault.
fn carry_chats(app: &AppHandle, carries: Vec<(String, migrate::Copies)>, to: &str, then: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let state = app.state::<App>();
    for (key, _) in &carries { session::end(&state, key); }
    let (keys, list): (Vec<String>, Vec<migrate::Copies>) = carries.into_iter().unzip();
    let list = list.concat();
    let written = migrate::copy_transcripts(&list)?;
    if let Err(e) = then() {
        migrate::undo(&written);
        return Err(e);
    }
    {
        let mut sids = state.sids.lock().unwrap();
        migrate::rehome(&mut sids, &keys, if to == need_vault(&state)? { "" } else { to });
        save_sids(app, &sids);
    }
    migrate::drop_transcripts(&list);
    Ok(())
}
/// One conversation moved to the workspace `to` with its transcript, as a general conversation there. Refused like a
/// project move's (migrate_chats), and when its agent's sessions stay in their vault or it read mail (`mail`, or its agent did) and `to` is a
/// team workspace. One that never started has nothing on disk: the webview moves it alone.
#[tauri::command]
async fn move_chat_workspace(app: AppHandle, key: String, title: String, mail: bool, to: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        let s = state.settings.lock().unwrap().clone();
        if !all_vaults(&s).iter().any(|v| *v == to) { return Err(trc_v("err.vault_unknown", &to)); }
        let Some(sess) = state.sids.lock().unwrap().get(&key).cloned() else { return Ok(()) };
        let from = if sess.vault.is_empty() { need_vault(&state)? } else { sess.vault };
        if from == to { return Ok(()); }
        let team = shared_vaults::list(&s).iter().any(|v| v.folder == to);
        let (out, carries) = migrate_chats(&app, &from, &to, team, &[json!({"key": key, "title": title, "mail": mail})])?;
        match out.first().and_then(|c| c["why"].as_str()) {
            Some("provider") => return Err(trc("err.mig_provider")),
            Some("mail") => return Err(trc("err.mig_mail")),
            _ => {}
        }
        carry_chats(&app, carries, &to, || Ok(()))
    }).await.map_err(|e| e.to_string())?
}
/// A workspace folder as migrate.rs and projects.rs read it: the folder, its work-state and its notes folder.
fn side_for(s: &Value, v: &str) -> Result<migrate::Side, String> {
    let st = vault::status(v, &vault_map(s, v));
    if st["ok"] != true { return Err(tr_v(ui_lang_of(s), "err.no_vault", v)); }
    Ok(migrate::Side { vault: v.into(), work_state: mapped(&st, "workState"), notes: mapped(&st, "notes") })
}
/// A workspace of Relay's (the main vault or one in the sidebar) as a Side; any other folder is refused.
fn workspace_side(state: &State<App>, workspace: &str) -> Result<(Value, migrate::Side), String> {
    let s = state.settings.lock().unwrap().clone();
    if !all_vaults(&s).iter().any(|v| v == workspace) { return Err(trc_v("err.vault_unknown", workspace)); }
    let side = side_for(&s, workspace)?;
    Ok((s, side))
}
/// A vault of cards writes its work-state from them: after a card changed, the index again.
fn reindex(app: &AppHandle, s: &Value, side: &migrate::Side) {
    if !migrate::cards(side) { return; }
    if shared_vaults::list(s).iter().any(|v| v.folder == side.vault) { shared_vaults::index_shared(app, &side.vault); } else { rebuild_index(app, &side.vault); }
}
fn today() -> String { chrono::Local::now().format("%Y-%m-%d").to_string() }
/// A new context in a workspace (projects.rs). Returns its note, relative to the workspace.
#[tauri::command]
async fn create_context(state: State<'_, App>, workspace: String, name: String) -> Result<String, String> {
    let (_, side) = workspace_side(&state, &workspace)?;
    on_files(move || projects::create_context(&side, &name, &today())).await
}
/// A new project in a context of a workspace, of note type `kind`, in `status`. Returns its note.
#[tauri::command]
async fn create_project(app: AppHandle, state: State<'_, App>, workspace: String, context: String, name: String, kind: String, status: String) -> Result<String, String> {
    let (s, side) = workspace_side(&state, &workspace)?;
    on_files(move || {
        let note = projects::create_project(&side, &context, &name, &kind, &status, &today())?;
        reindex(&app, &s, &side);
        Ok(note)
    }).await
}
/// The project types New project offers in a workspace.
#[tauri::command]
fn project_kinds(state: State<App>, workspace: String) -> Result<Vec<String>, String> {
    Ok(projects::kinds(&workspace_side(&state, &workspace)?.1.vault))
}
/// A project's state (Active, Blocked, Quiet, Paused), by its note name in its workspace.
#[tauri::command]
async fn set_project_state(app: AppHandle, state: State<'_, App>, workspace: String, name: String, status: String) -> Result<(), String> {
    let (s, side) = workspace_side(&state, &workspace)?;
    on_files(move || {
        projects::set_state(&side, &name, &status)?;
        reindex(&app, &s, &side);
        Ok(())
    }).await
}
/// A deleted project's row out of work-state (its files went with trash_path), or with `row` back in `context`
/// (Undo). Returns the row taken out, if any.
#[tauri::command]
async fn project_row(app: AppHandle, state: State<'_, App>, workspace: String, name: String, context: String, row: Option<String>) -> Result<Option<String>, String> {
    let (s, side) = workspace_side(&state, &workspace)?;
    on_files(move || {
        let out = match row { Some(r) => projects::restore_row(&side, &context, &r).map(|_| None), None => projects::drop_row(&side, &name) }?;
        reindex(&app, &s, &side);
        Ok(out)
    }).await
}
/// The garden (vaultcheck.rs `garden`): where the notes decay, as [{id, kind, context, path, paths, fix}].
#[tauri::command]
async fn vault_garden(state: State<'_, App>, workspace: String) -> Result<Value, String> {
    let (_, side) = workspace_side(&state, &workspace)?;
    on_files(move || Ok(json!(vaultcheck::garden(&side).iter().map(vaultcheck::Finding::json).collect::<Vec<_>>()))).await
}
/// The starter a workspace is checked against: the team one for a shared workspace, else the personal one.
fn starter_for(app: &AppHandle, s: &Value, workspace: &str) -> Result<vaultcheck::Starter, String> {
    let res = |p: &str| app.path().resolve(p, tauri::path::BaseDirectory::Resource).map_err(|e| e.to_string());
    let team = shared_vaults::list(s).iter().any(|v| v.folder == workspace);
    Ok(vaultcheck::Starter { template: res("default-vault")?, overlay: if team { Some(res("team-vault")?) } else { None } })
}
/// Only an admin writes to a shared workspace's structure: what it writes reaches every member.
fn admin_only(s: &Value, workspace: &str) -> Result<(), String> {
    if shared_vaults::list(s).iter().any(|v| v.folder == workspace && v.role == "member") { Err(trc("err.admin_only")) } else { Ok(()) }
}
/// The workspace check (vaultcheck.rs): [{id, kind, context, path, paths, fix}].
#[tauri::command]
async fn vault_check(app: AppHandle, state: State<'_, App>, workspace: String) -> Result<Value, String> {
    let (s, side) = workspace_side(&state, &workspace)?;
    let starter = starter_for(&app, &s, &workspace)?;
    on_files(move || Ok(json!(vaultcheck::check(&side, &starter).iter().map(vaultcheck::Finding::json).collect::<Vec<_>>()))).await
}
/// The plan of Tidy structure (tidy.rs) with the links its move would rewrite, read now and not written: {moves: [{kind,
/// from, to, renamed}], stay, links, notes}. The batch is what Apply moves, so these are its counts.
fn tidy_plan(side: &migrate::Side) -> Result<(tidy::Tidy, pagefiles::Batch), String> {
    let t = tidy::plan(side);
    let moves: Vec<(String, String)> = t.moves.iter().map(|m| (m.from.clone(), m.to.clone())).collect();
    let b = pagefiles::plan_batch(&side.vault, &moves)?;
    Ok((t, b))
}
fn tidy_json(t: &tidy::Tidy, b: &pagefiles::Batch) -> Value {
    let moves: Vec<Value> = t.moves.iter().map(|m| json!({"kind": m.kind, "from": m.from, "to": m.to, "renamed": m.renamed})).collect();
    json!({"moves": moves, "stay": t.stay, "links": b.links, "notes": b.edits.len()})
}
#[tauri::command]
async fn tidy_preview(state: State<'_, App>, workspace: String) -> Result<Value, String> {
    let (_, side) = workspace_side(&state, &workspace)?;
    on_files(move || tidy_plan(&side).map(|(t, b)| tidy_json(&t, &b))).await
}
/// Moves every note outside its home to it (tidy.rs, pagefiles::apply_batch) as one run, with Undo (`tidy_undo`). In a
/// shared workspace only an admin, and the whole run under the workspace's round lock: no round sees half of it, its
/// documents follow in the manifest, and the files that left their place pass the next round's delete brake.
#[tauri::command]
async fn tidy_apply(app: AppHandle, state: State<'_, App>, workspace: String) -> Result<Value, String> {
    let (s, side) = workspace_side(&state, &workspace)?;
    admin_only(&s, &workspace)?;
    let shared = shared_at(&state, std::path::Path::new(&vault::canon(&workspace)));
    let a = app.clone();
    let (t, b) = on_files(move || {
        let run = || -> Result<_, String> {
            let (t, b) = tidy_plan(&side)?;
            if b.moves.is_empty() { return Ok((t, b)); }
            pagefiles::apply_batch(&b)?;
            Ok((t, b))
        };
        let Some(id) = shared else { return run() };
        let hub = &a.state::<App>().shared;
        hub.with_vault(&id, || {
            let (t, b) = run()?;
            if let Err(e) = hub.moved_notes(&id, &b.root.to_string_lossy(), &b.moves) {
                pagefiles::undo_batch(&b).ok();
                return Err(format!("not moved: {e}"));
            }
            Ok((t, b))
        })
    }).await?;
    if b.moves.is_empty() { return Ok(tidy_json(&t, &b)); }
    if let Some(id) = shared_at(&state, &b.root) { app.state::<App>().shared.let_through(&id, b.gone.clone()); }
    watch::moved(&b.root, &b.moves.iter().map(|(_, to)| to.clone()).collect::<Vec<_>>(), &b.edits.iter().map(|(at, _, new)| (at.clone(), new.clone())).collect::<Vec<_>>());
    let out = tidy_json(&t, &b);
    state.tidied.lock().unwrap().insert(workspace, b);
    Ok(out)
}
/// Undo of the workspace's last `tidy_apply` or `vault_repair`: what it made gone, every note back, every link as it was, in a shared workspace as one run
/// again. A note edited since stays where it is and is named in the error.
#[tauri::command]
async fn tidy_undo(app: AppHandle, state: State<'_, App>, workspace: String) -> Result<usize, String> {
    let (s, side) = workspace_side(&state, &workspace)?;
    admin_only(&s, &workspace)?;
    let b = state.tidied.lock().unwrap().remove(&workspace).ok_or("nothing to undo")?;
    let shared = shared_at(&state, &b.root);
    let back: Vec<(String, String)> = b.moves.iter().map(|(from, to)| (to.clone(), from.clone())).collect();
    let (a, b2, shared_id) = (app.clone(), b.clone(), shared.clone());
    // what is where the notes go back from: its hash, for the next round's delete brake
    let a2 = app.clone();
    let left: Vec<(String, String)> = on_files(move || {
        let run = || -> Result<_, String> {
            let left = b2.moves.iter().map(|(_, to)| to).chain(b2.created.iter().map(|(at, _)| at)).filter_map(|at| std::fs::read(b2.root.join(at)).ok().map(|d| (at.clone(), relay_remote::sync::sha256_hex(&d)))).collect();
            let undone = pagefiles::undo_batch(&b2);
            reindex(&a2, &s, &side);
            undone?;
            Ok(left)
        };
        let Some(id) = shared_id else { return run() };
        let hub = &a.state::<App>().shared;
        hub.with_vault(&id, || {
            let left = run()?;
            hub.moved_notes(&id, &b2.root.to_string_lossy(), &back)?;
            Ok(left)
        })
    }).await?;
    if let Some(id) = shared {
        let hub = &app.state::<App>().shared;
        hub.forget_through(&id, &b.moves.iter().map(|(from, _)| from.clone()).collect::<Vec<_>>());
        hub.let_through(&id, left);
    }
    let was: std::collections::HashMap<&str, &str> = b.moves.iter().map(|(from, to)| (to.as_str(), from.as_str())).collect();
    watch::moved(&b.root, &b.moves.iter().map(|(from, _)| from.clone()).collect::<Vec<_>>(), &b.edits.iter().map(|(at, old, _)| (was.get(at.as_str()).copied().unwrap_or(at).to_string(), old.clone())).collect::<Vec<_>>());
    Ok(b.moves.len())
}
/// What `vault_repair` would write, read now and not written: [{path, key, old, new}] (vaultcheck::Change).
#[tauri::command]
async fn vault_repair_preview(app: AppHandle, state: State<'_, App>, workspace: String, ids: Vec<String>) -> Result<Value, String> {
    let (s, side) = workspace_side(&state, &workspace)?;
    let starter = starter_for(&app, &s, &workspace)?;
    on_files(move || vaultcheck::plan(&side, &starter, &ids, &today()).map(|r| json!(r.changes))).await
}
/// Repairs the findings `ids` of the check, with Undo (`tidy_undo`). In a shared workspace only an admin: what it writes reaches every member.
#[tauri::command]
async fn vault_repair(app: AppHandle, state: State<'_, App>, workspace: String, ids: Vec<String>) -> Result<usize, String> {
    let (s, side) = workspace_side(&state, &workspace)?;
    admin_only(&s, &workspace)?;
    let starter = starter_for(&app, &s, &workspace)?;
    let a = app.clone();
    let r = on_files(move || {
        let r = vaultcheck::repair(&side, &starter, &ids, &today())?;
        reindex(&a, &s, &side);
        Ok(r)
    }).await?;
    state.tidied.lock().unwrap().insert(workspace, r.batch);
    Ok(r.done)
}
/// "Not now" on a repo a conversation committed to: unlinked on purpose, it is not offered again.
#[tauri::command]
fn ignore_repo(state: State<App>, repo: String) -> Result<(), String> { relay_config::ignore_repo(&need_vault(&state)?, &repo) }
/// The repos a conversation committed to that no project has, and that the vault did not unlink on purpose, each
/// only once per conversation and run (a general conversation, which never asks, must not use up a project's ask).
/// `dirs`: checkouts or their main repos, found by commits.rs.
fn unlinked_repos(app: &AppHandle, key: &str, dirs: Vec<PathBuf>) -> Vec<String> {
    let st = app.state::<App>();
    let vault = st.settings.lock().unwrap()["vault"].as_str().unwrap_or("").to_string();
    let Some(cfg) = relay_config::load(&vault) else { return vec![] };
    let known = repo_projects(&vault);
    let mut asked = st.asked.lock().unwrap();
    dirs.iter().filter_map(|d| gh_repo(&d.to_string_lossy())).filter(|r| {
        !known.contains_key(r) && !cfg["repos"].as_object().is_some_and(|m| m.keys().any(|k| k.to_lowercase() == *r)) && asked.insert(format!("{key}\n{r}"))
    }).collect()
}
/// Set a project's icon in the vault (see relay_config::set_icon); both windows hear "icons-changed".
#[tauri::command]
fn set_project_icon(app: AppHandle, state: State<App>, project: String, kind: String, value: String) -> Result<(), String> {
    if project.is_empty() || project.len() > 120 { return Err("bad project".into()); }
    let (v, name) = project_home(&state, &project)?;
    relay_config::set_icon(&v, &name, &kind, &value)?;
    app.emit("icons-changed", ()).ok();
    Ok(())
}

/// Quick capture (the window ⌃⌥⌘N opens, anywhere.rs): the text as a note in the main vault's Inbox. Returns its path.
#[tauri::command]
async fn quick_capture_save(app: AppHandle, state: State<'_, App>, text: String) -> Result<String, String> {
    let root = PathBuf::from(vault::canon(&need_vault(&state)?));
    let path = on_files(move || inbox::capture(&root, &text, chrono::Local::now())).await?;
    app.emit("inbox-changed", ()).ok();
    Ok(path)
}
/// The Inbox of a workspace: [{path, text, modified}], newest first.
#[tauri::command]
async fn inbox_list(state: State<'_, App>, workspace: String) -> Result<Vec<Value>, String> {
    let root = changes_root(&state, &workspace)?;
    on_files(move || Ok(inbox::list(&root))).await
}
/// The workspace's type registry (types.rs): {types: [{name, home?, template?, required, fields: [{key, kind, values?,
/// target?}], columns?, sort?}]}.
#[tauri::command]
fn note_types(state: State<App>, workspace: String) -> Result<types::Registry, String> {
    Ok(types::load(&changes_root(&state, &workspace)?))
}
/// The folder a note of type `kind` goes to in a workspace (its home in the type registry, types.rs), relative, for a
/// note of this year; None for a type without a home of its own.
#[tauri::command]
fn inbox_home(state: State<App>, workspace: String, kind: String) -> Result<Option<String>, String> {
    let root = changes_root(&state, &workspace)?;
    let year = chrono::Local::now().format("%Y").to_string();
    Ok(types::load(&root).home_of(&kind, "").map(|home| homes::home(&root, home, &year)).and_then(|p| p.strip_prefix(&root).ok().map(|r| r.to_string_lossy().into_owned())))
}
const FILE_PROMPT: &str = agent_core::prompt::text(include_str!("../../prompts/conversation/inbox-file.md"));
/// File with Claude (or Codex): one read-only run over the Inbox's notes that proposes, per note, a title, type, folder and
/// links (inbox.rs `parse` keeps only what is safe). Nothing is written. Returns {at (ms), items: [{path, title, type,
/// dest, links: [{k, v}]}]}; a note it said nothing about has dest "Inbox", meaning it stays.
#[tauri::command]
async fn inbox_propose(app: AppHandle, state: State<'_, App>, workspace: String) -> Result<Value, String> {
    let (s, _) = workspace_side(&state, &workspace)?;
    let root = changes_root(&state, &workspace)?;
    let p = job_agent(&s)?;
    let (r, year) = (root.clone(), chrono::Local::now().format("%Y").to_string());
    let (prompt, paths, known) = on_files(move || {
        let reg = types::load(&r);
        let homes: Vec<(&str, String)> = reg.homes().into_iter().map(|k| (k, homes::home(&r, k, &year).strip_prefix(&r).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default())).collect();
        let (prompt, paths) = inbox::prompt(&r, FILE_PROMPT, &homes);
        Ok((prompt, paths, inbox::stems(&r)))
    }).await?;
    if paths.is_empty() { return Ok(json!({"at": usage::now_ms(), "items": []})); }
    let eb = in_vault(env_of(&app, &state, p), workspace.clone());
    let account = account_of(&state, p, "", "sonnet");
    let answer = agent_job(&app, &state, p, eb, account, None, prompt, JobTools::Read).await?;
    let items: Vec<Value> = inbox::parse(&answer, &paths, &known).iter().map(inbox::item_json).collect();
    Ok(json!({"at": usage::now_ms(), "items": items}))
}
/// Accept proposals: each note gets its frontmatter and moves to its folder (pagefiles keeps every link to it). One
/// entry in the Changes feed holds all of them, source "inbox", so each filing can be undone there. Returns
/// {filed: [{path, to}], failed: [{path, error}]}; a note that failed stays as it was.
#[tauri::command]
async fn inbox_accept(app: AppHandle, state: State<'_, App>, workspace: String, items: Vec<Value>) -> Result<Value, String> {
    let root = changes_root(&state, &workspace)?;
    // in a shared workspace any member files their notes: the run is under its round lock, as a Tidy is
    let shared = shared_at(&state, &root);
    let roots = page_roots(&state)?;
    let hubapp = app.clone();
    let out = on_files(move || {
        let known = inbox::stems(&root);
        let (mut filed, mut failed, mut notes, mut done, mut gone, mut later) = (vec![], vec![], vec![], vec![], vec![], vec![]);
        let mut run = || -> Result<(), String> {
        for v in &items {
            let Some(item) = inbox::item_of(v, &known) else { continue };
            match inbox::accept(&roots, &root, &item, shared.is_some()) {
                Ok((f, plan)) => {
                    // a shared workspace's document follows its note in the manifest; when it cannot, the note goes back
                    if let Some(id) = &shared {
                        if let Err(e) = hubapp.state::<App>().shared.moved_notes(id, &root.to_string_lossy(), &[(f.from.clone(), f.to.clone())]) {
                            inbox::revert(&roots, &root, &f);
                            failed.push(json!({"path": item.path, "error": format!("not moved: {e}")}));
                            continue;
                        }
                    }
                    gone.extend(plan.gone.clone());
                    if shared.is_some() { later.push(f.clone()); }
                    let edits: Vec<(String, String)> = plan.edits.iter().map(|(at, _, new)| (at.clone(), new.clone())).collect();
                    watch::moved(&plan.root, &pagefiles::files(&plan.root, &plan.to), &edits);
                    filed.push(json!({"path": f.from, "to": f.to}));
                    notes.push((f.from, Some(f.before), None));
                    notes.push((f.to, None, Some(f.after)));
                    done.push(item);
                }
                Err(error) => failed.push(json!({"path": item.path, "error": error})),
            }
        }
        Ok(())
        };
        match &shared {
            Some(id) => hubapp.state::<App>().shared.with_vault(id, run)?,
            None => run()?,
        }
        // the old paths pass the next round's delete brake as moves, while the server still has what they held
        if let Some(id) = &shared {
            hubapp.state::<App>().shared.let_through(id, gone);
            // the frontmatter of what moved, in a round after the move (inbox.rs `accept`)
            let (h, id, root, folder) = (hubapp.clone(), id.clone(), root.clone(), vault::canon(&root.to_string_lossy()));
            shared_vaults::sync_now();
            std::thread::spawn(move || {
                // the loop takes the ask, the round runs under the vault's lock: the lock free again, the move is out
                for _ in 0..50 { if !shared_vaults::pending() { break; } std::thread::sleep(std::time::Duration::from_millis(100)); }
                let hub = &h.state::<App>().shared;
                hub.with_vault(&id, || {
                    for f in &later { if inbox::finish(&root, f) { hub.absorb(&id, &folder, &f.to, "relay"); } }
                });
            });
        }
        let reason = inbox::reason(&done.iter().collect::<Vec<_>>());
        let recorded = if done.is_empty() { None } else { changes::record_files(&root, "inbox", "", &reason, &notes)? };
        Ok((json!({"filed": filed, "failed": failed}), recorded.is_some()))
    }).await?;
    if out.1 { app.emit("changes-changed", ()).ok(); }
    app.emit("inbox-changed", ()).ok();
    Ok(out.0)
}

/// A vault note a conversation links to, for the right panel or a page: {path (relative to the vault), text, modified}.
#[tauri::command(async)]
fn read_note(state: State<App>, target: String) -> Result<Value, String> {
    let v = need_vault(&state)?;
    // the main vault first, then the shared ones; a shared vault's note by its absolute path
    let found = vault::note(&v, &target).or_else(|| extra_vaults(&state.settings.lock().unwrap()).iter().find_map(|e| {
        vault::note(e, &target).map(|(path, text)| (vault::resolve(&vault::canon(e), &path).to_string_lossy().into_owned(), text))
    }));
    // when it was last changed, for a page's "Edited 2 h ago" (ms since the epoch, 0 when the file system does not say)
    let modified = |path: &str| {
        let abs = if path.starts_with('/') { PathBuf::from(path) } else { PathBuf::from(vault::canon(&v)).join(path) };
        fs::metadata(abs).and_then(|m| m.modified()).ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
    };
    found.map(|(path, text)| json!({"hash": vault::text_hash(&text), "modified": modified(&path), "path": path, "text": text}))
        .ok_or_else(|| tr_v(ui_lang_of(&state.settings.lock().unwrap()), "err.note", &target))
}

/// The meeting note of calendar event `event` held on `day` (YYYY-MM-DD), by its frontmatter `event:`: the note's path.
/// The folder a new note of `kind` ("meeting") for `day` (YYYY-MM-DD) goes into, relative to the vault; made when missing.
#[tauri::command]
fn note_home(state: State<App>, kind: String, day: String) -> Result<String, String> {
    let vault = PathBuf::from(need_vault(&state)?);
    let year = homes::year_of(&day).ok_or("not a day")?;
    let folder = homes::home(&vault, &kind, year);
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    Ok(folder.strip_prefix(&vault).map_err(|e| e.to_string())?.to_string_lossy().into_owned())
}
#[tauri::command(async)]
fn note_by_event(state: State<App>, day: String, event: String) -> Result<Option<String>, String> {
    Ok(vault::note_by_event(&need_vault(&state)?, &day, &event))
}

/// Writes a page's text over its note (`vault::write_note`): the main vault's by its relative path, another
/// workspace's by its absolute one. `expect` is the hash `read_note` gave; "changed" when the file changed since,
/// unless `force`. A shared workspace's file goes out with its next round, through that round's own guards.
#[tauri::command]
fn write_note(state: State<App>, target: String, text: String, expect: String, force: bool) -> Result<Value, String> {
    let v = need_vault(&state)?;
    let roots: Vec<String> = std::iter::once(v).chain(extra_vaults(&state.settings.lock().unwrap())).collect();
    let hash = vault::write_note(&roots, &target, &text, &expect, force)?;
    changes::typed(&vault::resolve(&vault::canon(&roots[0]), &target), &text);
    related::touched(&vault::resolve(&vault::canon(&roots[0]), &target)); // the watcher is a moment behind
    watch::wrote(&roots[0], &target, &hash); // not an outside change: the watcher stays quiet about it
    // a shared workspace's note that is a document: the page's save becomes an edit of it
    if let Some((id, folder, rel)) = shared_note(&state, &target) { state.shared.absorb(&id, &folder, &rel, "relay"); }
    Ok(json!({"hash": hash}))
}
/// The shared vault an absolute note path is in: (vault id, its folder as set, the path relative to it).
fn shared_note(state: &State<App>, target: &str) -> Option<(String, String, String)> {
    let s = state.settings.lock().unwrap().clone();
    shared_vaults::list(&s).into_iter().find_map(|v| {
        let (set, canon) = (v.folder.trim_end_matches('/').to_string(), vault::canon(&v.folder));
        [set, canon].iter().find_map(|f| target.strip_prefix(f.as_str()).and_then(|r| r.strip_prefix('/')).map(String::from)).map(|rel| (v.id, v.folder, rel))
    })
}
/// A note changed outside Relay (the watcher, through the page that heard of it; `by` "claude" when a conversation's
/// file tool wrote it): in a shared workspace, a document's file change becomes an edit of the document.
#[tauri::command]
fn shared_doc_absorb(state: State<App>, path: String, by: String) {
    let by = if matches!(by.as_str(), "claude" | "relay") { by } else { "disk".into() };
    if let Some((id, folder, rel)) = shared_note(&state, &path) { state.shared.absorb(&id, &folder, &rel, &by); }
}

/// A page's note opened in a shared workspace: when it is a document, its id, everything this Mac has of it (Yjs v1,
/// base64), this device's fingerprint and the name its cursor shows to others; None for any other note, which an
/// editor saves as a file.
#[tauri::command]
fn shared_doc_open(state: State<App>, path: String) -> Option<Value> {
    let (vault, _, rel) = shared_note(&state, &path)?;
    let (doc, update) = state.shared.doc_open(&vault, &rel)?;
    Some(json!({"vault": vault, "doc": doc, "state": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, update), "me": state.machines.id.fingerprint(), "name": sys_name()}))
}
/// An edit made in a page's editor to a document (Yjs v1 update, base64): into it and sent, the note written out.
#[tauri::command]
async fn shared_doc_edit(app: AppHandle, path: String, doc: String, update: String) -> Result<(), String> {
    let u = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, update).map_err(|e| e.to_string())?;
    on_files(move || {
        let state = app.state::<App>();
        let (vault, folder, _) = shared_note(&state, &path).ok_or("not a shared workspace's note")?;
        state.shared.doc_edit(&vault, &folder, &doc, &u)
    }).await
}
/// A page's history, newest first. A shared workspace's document: its sessions from the log (`Docs::history`), each
/// author named as the server lists the members. Any other note: the commits of its workspace's git repo that changed
/// it, when it is in one. `kind`: "doc", "git" or "none".
#[tauri::command]
async fn page_history(app: AppHandle, state: State<'_, App>, path: String) -> Result<Value, String> {
    if let Some((vault, _, rel)) = shared_note(&state, &path) {
        if state.shared.loaded_docs(&vault).is_some_and(|d| d.paths().contains_key(&rel)) {
            let names = shared_vaults::member_names(&state, &vault).await;
            let versions = on_files(move || app.state::<App>().shared.doc_history(&vault, &rel).unwrap_or_else(|| Ok(vec![]))).await?;
            let named = |fp: &str| shared_vaults::name_of(&names, fp);
            return Ok(json!({"kind": "doc", "versions": versions.iter().rev().map(|v| json!({
                "key": v.to.to_string(), "author": named(&v.author), "by": v.by, "at": v.end, "text": v.text, "added": v.added, "removed": v.removed,
            })).collect::<Vec<_>>()}));
        }
    }
    let abs = if path.starts_with('/') { PathBuf::from(&path) } else { PathBuf::from(vault::canon(&need_vault(&state)?)).join(&path) };
    let env = state.path.clone();
    on_files(move || {
        let dir = abs.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(top) = git::top_of(&dir, &env) else { return Ok(json!({"kind": "none", "versions": []})) };
        let canon = vault::canon_path;
        let rel = canon(&abs).strip_prefix(canon(std::path::Path::new(&top))).map(|r| r.to_string_lossy().into_owned()).map_err(|_| "not in its repo".to_string())?;
        // ponytail: the newest 100 commits of the note; "Load older" when someone needs further back
        Ok(json!({"kind": "git", "versions": git::file_history(&top, &rel, 100, &env)?}))
    }).await
}
/// Where a page's comments live: a shared workspace's document (vault id, document id) or a note of this Mac's own (its
/// workspace folder, the note's path there).
enum Commented { Doc(String, String), File(PathBuf, String) }
fn commented(state: &State<App>, target: &str) -> Result<Commented, String> {
    if let Some((vault, _, rel)) = shared_note(state, target) {
        if let Some(doc) = state.shared.loaded_docs(&vault).and_then(|d| d.paths().get(&rel).cloned()) { return Ok(Commented::Doc(vault, doc)); }
    }
    let roots = { let s = state.settings.lock().unwrap(); policy::all_vaults(&s) };
    comments::locate(&roots, target).map(|(r, rel)| Commented::File(r, rel)).ok_or_else(|| format!("not a note of a workspace: {target}"))
}
/// A page's comment threads (comments.rs): `kind` "doc" (shared, every member's) or "file" (this Mac's own).
pub(crate) async fn comments_of(state: &State<'_, App>, target: &str) -> Result<Value, String> {
    match commented(state, target)? {
        Commented::Doc(vault, doc) => {
            let names = shared_vaults::member_names(state, &vault).await;
            let docs = state.shared.loaded_docs(&vault).ok_or("the workspace's documents are not loaded yet")?;
            let entries: Vec<comments::Entry> = docs.comments(&doc).into_iter().filter_map(|(k, a, v)| Some((k, a, serde_json::from_str(&v).ok()?))).collect();
            let name = |a: &str| shared_vaults::name_of(&names, a);
            let me = docs.me().to_string();
            // who an @ in a comment may name (ticket 12): the other members, by the first 16 hex a mention keeps
            let members: Vec<Value> = names.iter().map(|(fp, n)| (fp.chars().take(16).collect::<String>(), n)).filter(|(fp, _)| *fp != me)
                .map(|(fp, n)| json!({"fp": fp, "name": n})).collect();
            Ok(json!({"kind": "doc", "doc": doc, "members": members, "threads": comments::threads(&entries, &|a| a == me, &name)}))
        }
        Commented::File(root, rel) => {
            let me = sys_name();
            Ok(json!({"kind": "file", "threads": comments::threads(&comments::read_local(&root, &rel), &|_| true, &|_| me.clone())}))
        }
    }
}
/// A comment entry added to a page (`comments::entry`): its key.
pub(crate) fn comment_add(state: &State<App>, target: &str, kind: &str, on: &str, text: &str, quote: &str, anchor: &Value, mentions: &[String]) -> Result<String, String> {
    let v = comments::entry(kind, on, text, quote, anchor, mentions)?;
    let key = comments::new_key();
    match commented(state, target)? {
        Commented::Doc(vault, doc) => state.shared.loaded_docs(&vault).ok_or("the workspace's documents are not loaded yet")?.put_comment(&doc, &key, &v.to_string())?,
        Commented::File(root, rel) => comments::add_local(&root, &rel, &key, v)?,
    }
    Ok(key)
}
/// A page's comment threads (ticket 11).
#[tauri::command]
async fn page_comments(state: State<'_, App>, path: String) -> Result<Value, String> { comments_of(&state, &path).await }
/// A comment, reply, resolve, reopen or delete on a page; `anchor` and `quote` for a new comment.
#[tauri::command]
async fn page_comment(app: AppHandle, path: String, kind: String, on: String, text: String, quote: String, anchor: Value, mentions: Option<Vec<String>>) -> Result<String, String> {
    on_files(move || comment_add(&app.state::<App>(), &path, &kind, &on, &text, &quote, &anchor, &mentions.unwrap_or_default())).await
}
/// A shared workspace's comment entries of a document, as comments.rs reads them.
fn entries_of(docs: &relay_remote::docs::Docs, id: &str) -> Vec<comments::Entry> {
    docs.comments(id).into_iter().filter_map(|(k, a, v)| Some((k, a, serde_json::from_str(&v).ok()?))).collect()
}
/// The Inbox of the workspace in `folder` (ticket 12): its open comment threads that mention this Mac's member or are on a
/// page this Mac edited, newest first, each with the page it is on. Empty for a workspace of this Mac's own.
#[tauri::command]
async fn workspace_inbox(state: State<'_, App>, folder: String) -> Result<Vec<Value>, String> {
    let Some(v) = shared_vaults::list(&state.settings.lock().unwrap()).into_iter().find(|v| v.folder == folder) else { return Ok(vec![]) };
    let Some(docs) = state.shared.loaded_docs(&v.id) else { return Ok(vec![]) };
    let names = shared_vaults::member_names(&state, &v.id).await;
    let me = docs.me().to_string();
    let mut out: Vec<Value> = docs.paths().into_iter().flat_map(|(rel, id)| {
        let edited = docs.edited(&id);
        let page = format!("{}/{rel}", v.folder.trim_end_matches('/'));
        comments::threads(&entries_of(&docs, &id), &|a| a == me, &|a| shared_vaults::name_of(&names, a)).into_iter()
            .filter(move |t| t["resolved"] != true && (t["mentionsMe"] == true || edited))
            .map(move |t| json!({"page": page, "thread": t})).collect::<Vec<_>>()
    }).collect();
    out.sort_by_key(|x| std::cmp::Reverse(x["thread"]["at"].as_u64().unwrap_or(0)));
    Ok(out)
}
/// Ticket 12: the comments in a shared workspace that mention this Mac's member and were not told yet, each a banner,
/// once (the keys told are kept beside its documents, so a restart tells nothing again), and a bare push to this Mac's
/// phones (ntfy.sh is public: no name, no text). The first look at a workspace only notes what is there, so an update of
/// Relay tells nothing old.
fn tell_mentions(h: &AppHandle, v: &shared_vaults::Shared) {
    let st = h.state::<App>();
    let Some(docs) = st.shared.loaded_docs(&v.id) else { return };
    let me = docs.me().to_string();
    let file = data_dir(h).join("shared-docs").join(&v.id).join("mentions-seen.json");
    let first = comments::load_seen(&file).is_none();
    let mut seen = comments::load_seen(&file).unwrap_or_default();
    let mut told = vec![];
    for (_, id) in docs.paths() {
        for (key, author) in comments::fresh_mentions(&entries_of(&docs, &id), &|m| m == me, &seen) { seen.insert(key); told.push(author); }
    }
    if told.is_empty() && !first { return; }
    comments::save_seen(&file, &seen);
    if first { return; }
    let s = st.settings.lock().unwrap().clone();
    let lang = ui_lang_of(&s);
    let names = shared_vaults::member_names_now(&st, &v.id);
    for author in &told {
        notify::notify(h.clone(), String::new(), v.name.clone(), tr_v(lang, "ws.mentioned", &shared_vaults::name_of(&names, author)), Some(format!("mention:{}", v.id)));
    }
    for m in machines::runners(&s) {
        let Ok(key) = mirror::key(&data_dir(h), m["id"].as_str().unwrap_or("")) else { continue };
        let text = tr(lang, "ws.mentionedPush");
        std::thread::spawn(move || {
            std::process::Command::new("curl").args(["-fsS", "-m", "10", "-H", "Title: Relay", "-d", &text, &ntfy_url(&key)])
                .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().ok();
        });
    }
}
/// A shared workspace's document made a version from its history again, as this Mac's edit (`page_history` "doc").
#[tauri::command]
async fn page_restore(app: AppHandle, path: String, text: String) -> Result<(), String> {
    on_files(move || {
        let state = app.state::<App>();
        let (vault, folder, rel) = shared_note(&state, &path).ok_or("not a shared workspace's note")?;
        state.shared.doc_restore(&vault, &folder, &rel, &text)
    }).await
}
/// This Mac's cursor on a document's page (JSON from the editor), to the other members on the live channel.
#[tauri::command]
async fn shared_awareness(app: AppHandle, path: String, doc: String, body: String) -> Result<(), String> {
    on_files(move || {
        let state = app.state::<App>();
        let (vault, _, _) = shared_note(&state, &path).ok_or("not a shared workspace's note")?;
        state.shared.send_awareness(&vault, &doc, &body)
    }).await
}

/// The workspace roots the Pages tab's file operations may touch: the main vault, then the other workspace folders.
fn page_roots(state: &State<App>) -> Result<Vec<String>, String> {
    let v = need_vault(state)?;
    Ok(std::iter::once(v).chain(extra_vaults(&state.settings.lock().unwrap())).collect())
}
/// The shared vault whose folder `root` is, if any.
fn shared_at(state: &State<App>, root: &std::path::Path) -> Option<String> {
    let s = state.settings.lock().unwrap().clone();
    shared_vaults::list(&s).into_iter().find(|v| vault::canon(&v.folder) == root.to_string_lossy()).map(|v| v.id)
}
/// A file operation off the main thread: a workspace with thousands of notes is read and written whole.
async fn on_files<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}
/// A new empty page `name`.md, or with `folder` a folder, in `parent` (absolute: a workspace folder or one in it).
/// Returns its path relative to the workspace.
#[tauri::command]
async fn create_note(state: State<'_, App>, parent: String, name: String, folder: bool) -> Result<String, String> {
    let roots = page_roots(&state)?;
    on_files(move || pagefiles::create(&roots, &parent, &name, folder)).await
}
/// The name a new page in `parent` gets: `name`, else `name 1`… when taken.
#[tauri::command]
async fn free_page_name(state: State<'_, App>, parent: String, name: String) -> Result<String, String> {
    let roots = page_roots(&state)?;
    on_files(move || pagefiles::free_name(&roots, &parent, &name)).await
}
/// A copy of a page next to it ("Name copy.md"), its path relative to the workspace.
#[tauri::command]
async fn duplicate_note(state: State<'_, App>, target: String) -> Result<String, String> {
    let roots = page_roots(&state)?;
    on_files(move || pagefiles::duplicate(&roots, &target)).await
}
/// Rename or move a page or folder within its workspace (absolute paths), rewriting the links to it. `dry`: only
/// count them. Returns {links, notes, path} (path relative to the workspace). In a shared workspace the files that
/// left their place pass the next round's delete brake as deletes on the server, while it still has what they held.
#[tauri::command]
async fn move_path(app: AppHandle, state: State<'_, App>, from: String, to: String, dry: bool) -> Result<Value, String> {
    pagefiles::may_rename(&from, &to)?;
    let roots = page_roots(&state)?;
    let shared = pagefiles::locate(&roots, &from).ok().and_then(|(root, _, _)| shared_at(&state, &root).map(|id| (id, root.to_string_lossy().into_owned())));
    let a = app.clone();
    let plan = on_files(move || {
        let p = pagefiles::plan(&roots, &from, &to)?;
        if dry { return Ok(p); }
        let Some((id, folder)) = shared else { return pagefiles::apply(&p).map(|_| p) };
        // in a shared workspace, under its round lock: the move, then its documents follow in the manifest before an
        // export can run; a document that cannot follow moves the files back
        let hub = &a.state::<App>().shared;
        hub.with_vault(&id, || {
            pagefiles::apply(&p)?;
            let rel = |x: &std::path::Path| x.strip_prefix(&p.root).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
            let (f, t) = (rel(&p.from), rel(&p.to));
            let moves: Vec<(String, String)> = pagefiles::files(&p.root, &p.to).into_iter().filter_map(|now| now.strip_prefix(&t).map(|tail| (format!("{f}{tail}"), now.clone()))).collect();
            if let Err(e) = hub.moved_notes(&id, &folder, &moves) {
                if let Ok(back) = pagefiles::plan(&roots, &p.to.to_string_lossy(), &p.from.to_string_lossy()) { pagefiles::apply(&back).ok(); }
                return Err(format!("not moved: {e}"));
            }
            Ok(p)
        })
    }).await?;
    if !dry {
        if let Some(id) = shared_at(&state, &plan.root) { app.state::<App>().shared.let_through(&id, plan.gone.clone()); }
        // Relay's own move: quiet for the watcher, the rewritten notes come to an open page as relinked
        let edits: Vec<(String, String)> = plan.edits.iter().map(|(at, _, new)| (at.clone(), new.clone())).collect();
        watch::moved(&plan.root, &pagefiles::files(&plan.root, &plan.to), &edits);
    }
    Ok(json!({"links": plan.links, "notes": plan.edits.len(), "path": plan.rel_to}))
}
/// A page or folder into its workspace's .trash/. Returns {root, trash, path}: what `restore_path` takes for Undo. In a
/// shared workspace this is a delete like any other: the sync's brake counts it.
#[tauri::command]
async fn trash_path(app: AppHandle, state: State<'_, App>, target: String) -> Result<Value, String> {
    let roots = page_roots(&state)?;
    let shared = pagefiles::locate(&roots, &target).ok().and_then(|(root, _, _)| shared_at(&state, std::path::Path::new(&vault::canon(&root.to_string_lossy()))));
    let a = app.clone();
    let (root, trash, path) = on_files(move || {
        let go = || {
            let (root, _, _) = pagefiles::locate(&roots, &target)?;
            pagefiles::trash(&roots, &target).map(|(t, p)| (root, t, p))
        };
        let Some(id) = shared else { return go() };
        // in a shared workspace, under its round lock: a round between the two would write the notes that are
        // documents back from the manifest. Each one goes out of it too, so its file goes from every Mac.
        let hub = &a.state::<App>().shared;
        hub.with_vault(&id, || {
            let (root, trash, path) = go()?;
            if let Some(docs) = hub.loaded_docs(&id) {
                let under = format!("{path}/");
                for rel in docs.paths().into_keys().filter(|p| *p == path || p.starts_with(&under)) { docs.remove(&rel).ok(); }
            }
            Ok((root, trash, path))
        })
    }).await?;
    Ok(json!({"root": root, "trash": trash, "path": path}))
}
/// Undo of `trash_path`; whatever was let through for those paths no longer is.
#[tauri::command]
async fn restore_path(app: AppHandle, state: State<'_, App>, root: String, trash: String, path: String) -> Result<(), String> {
    let roots = page_roots(&state)?;
    let (r, p) = (root.clone(), path.clone());
    on_files(move || pagefiles::restore(&roots, &r, &trash, &p)).await?;
    let root = std::path::PathBuf::from(vault::canon(&root));
    if let Some(id) = shared_at(&state, &root) {
        let back = pagefiles::files(&root, &root.join(&path));
        app.state::<App>().shared.forget_through(&id, &back);
        // a deleted document comes back in the manifest too
        if let Some(docs) = app.state::<App>().shared.loaded_docs(&id) { for rel in &back { docs.restore(rel).ok(); } }
    }
    Ok(())
}

/// The workspace a page is in and the page's path in it: the main vault's pages by their relative path, another
/// workspace's by its absolute one.
fn page_root(state: &State<App>, page: &str) -> Result<(PathBuf, String), String> {
    let roots = page_roots(state)?;
    let abs = if page.starts_with('/') { page.to_string() } else { format!("{}/{page}", vault::canon(&roots[0])) };
    let (root, _, rel) = pagefiles::locate(&roots, &abs)?;
    Ok((root, rel))
}
fn this_year() -> String { chrono::Local::now().format("%Y").to_string() }
/// Files dropped, copied in Finder or picked with / → File copied into the page's workspace, in its attachments folder
/// (`Attachments/<YYYY>`, or Obsidian's). One answer per path: {path, link} (what the page embeds by), or {tooLarge,
/// name, size} for a file over 25 MB, of which nothing is copied.
#[tauri::command]
async fn attach_copy(state: State<'_, App>, page: String, paths: Vec<String>) -> Result<Vec<Value>, String> {
    let (root, _) = page_root(&state, &page)?;
    on_files(move || paths.iter().map(|p| attach::copy_in(&root, &this_year(), std::path::Path::new(p)).map(|c| c.json())).collect()).await
}
/// A file pasted into a page (its bytes as base64) saved as `name` in the page's attachments folder; the answer as in
/// `attach_copy`.
#[tauri::command]
async fn attach_save(state: State<'_, App>, page: String, name: String, data: String) -> Result<Value, String> {
    use base64::Engine;
    let (root, _) = page_root(&state, &page)?;
    on_files(move || {
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
        attach::save(&root, &this_year(), &name, &bytes).map(|c| c.json())
    }).await
}
/// The folder (relative to the workspace) a file added to this page is copied to.
#[tauri::command]
fn attach_dest(state: State<App>, page: String) -> Result<String, String> {
    let (root, _) = page_root(&state, &page)?;
    Ok(attach::dest(&root, &this_year()))
}
/// What a page needs to draw its embeds `targets`: where each one is and what it is (see attach::info).
#[tauri::command]
async fn embed_info(state: State<'_, App>, page: String, targets: Vec<String>) -> Result<Vec<Value>, String> {
    let (root, rel) = page_root(&state, &page)?;
    on_files(move || Ok(attach::info(&root, &rel, &targets))).await
}

/// The values `key` has in the frontmatter of the workspace folder's notes, most used first, for a page's property to
/// offer. Only the main vault or another workspace folder.
#[tauri::command]
async fn property_values(state: State<'_, App>, folder: String, key: String) -> Result<Value, String> {
    let v = need_vault(&state)?;
    let roots: Vec<String> = std::iter::once(v).chain(extra_vaults(&state.settings.lock().unwrap())).collect();
    if !roots.iter().any(|r| vault::canon(r) == vault::canon(&folder)) { return Err(format!("not a workspace: {folder}")); }
    tauri::async_runtime::spawn_blocking(move || vault::property_values(&folder, &key)).await.map_err(|e| e.to_string()).map(Value::from)
}

/// The notes a conversation may link to, {root (the main vault, canonical), notes}: the main vault's relative to it,
/// the shared vaults' as absolute paths.
#[tauri::command]
async fn vault_notes(state: State<'_, App>) -> Result<Value, String> {
    let main = need_vault(&state)?;
    let extra = extra_vaults(&state.settings.lock().unwrap());
    tauri::async_runtime::spawn_blocking(move || {
        let (root, mut notes) = vault::notes(&main);
        for e in extra {
            let (r, list) = vault::notes(&e);
            notes.extend(list.into_iter().map(|n| format!("{r}/{n}")));
        }
        Ok(json!({"root": root, "notes": notes}))
    }).await.map_err(|e| e.to_string())?
}

/// The vault notes closest to what a conversation is about, [{path, title, snippet}], from the full-text index.
#[tauri::command]
async fn related_notes(app: AppHandle, state: State<'_, App>, text: String) -> Result<Value, String> {
    let v = need_vault(&state)?;
    let db = index_dir(&app);
    tauri::async_runtime::spawn_blocking(move || related::related(&db, &v, &text, 12)).await.map_err(|e| e.to_string())?.map(Value::from)
}

/// The configured vault: path, mapping, found per path, ok.
/// The extra vaults as the last snapshot read them: [{vault, error}].
#[tauri::command]
fn extra_vaults_status(state: State<App>) -> Value { state.extra.lock().unwrap().clone() }
#[tauri::command]
fn vault_status(state: State<App>) -> Value { vault_of(&state.settings.lock().unwrap()) }

/// The mapping for a folder being set up: detected, with what settings.json already had for it.
#[tauri::command]
async fn detect_vault(state: State<'_, App>, path: String) -> Result<Value, String> {
    let stored = state.settings.lock().unwrap()["vaults"].clone();
    let (v, m) = vault::detect(&path);
    let known = relay_config::load(&v).map(|c| c["paths"].clone()).filter(Value::is_object).unwrap_or_else(|| stored[&v].clone());
    Ok(vault::status(&v, &vault::merge(&m, &known)))
}

/// A first start without a vault of one's own: the starter vault from the app's resources, copied to ~/Relay
/// (an existing vault there is kept). Returns its status, for the welcome screen to save like a picked one.
#[tauri::command]
fn create_default_vault(app: AppHandle, state: State<App>) -> Result<Value, String> {
    let lang = ui_lang_of(&state.settings.lock().unwrap());
    let src = app.path().resolve("default-vault", tauri::path::BaseDirectory::Resource).map_err(|e| e.to_string())?;
    let dest = PathBuf::from(home()).join(vault::DEFAULT_DIR);
    vault::create_default(&src, &dest).map_err(|e| if e.starts_with("err.") { tr_v(lang, &e, &dest.to_string_lossy()) } else { e })?;
    let (v, m) = vault::detect(&dest.to_string_lossy());
    Ok(vault::status(&v, &m))
}

/// Found / missing for a mapping being edited, without detection.
#[tauri::command]
fn check_vault(path: String, map: Value) -> Value { vault::status(&path, &vault::merge(&json!({}), &map)) }

// ---------- Agent providers (agents.rs, packages/agent-*): the app owns the processes, sessions.json and the
// pending folder; a provider builds the command, turns its output into agent_core::Event, reads its own logs.

/// env_of for one conversation: in the extra vault its session runs in, where the provider keeps its transcripts.
fn env_for(app: &AppHandle, st: &App, p: &dyn AgentProvider, key: &str) -> EnvBuf {
    let v = st.sids.lock().unwrap().get(key).map(|s| s.vault.clone()).unwrap_or_default();
    in_vault(env_of(app, st, p), v)
}
fn in_vault(mut eb: EnvBuf, vault: String) -> EnvBuf { if !vault.is_empty() { eb.vault = vault; } eb }

/// A provider's Env, owned, so it can go to a blocking thread.
struct EnvBuf { home: String, vault: String, path: String, bin: String, pending: PathBuf, grants: agent_core::Grants, opts: Value }
impl EnvBuf {
    fn env(&self) -> agent_core::Env<'_> { agent_core::Env { home: &self.home, vault: &self.vault, path: &self.path, bin: &self.bin, pending: &self.pending, grants: &self.grants, opts: &self.opts } }
}
fn env_of(app: &AppHandle, st: &App, p: &dyn AgentProvider) -> EnvBuf {
    // the accounts conversations were recorded on, also one removed from the list since: its transcripts are still there
    // (not one of a work machine: its folder is there, session/account.rs)
    let recorded: Vec<String> = st.sids.lock().unwrap().values().filter(|x| x.provider == p.id() && !session::here(&x.account).is_empty()).map(|x| x.account.clone()).collect();
    // "most room" is not a folder: the account a new conversation gets now (read before the settings lock)
    let roomy = account_of(st, p, "", "");
    let s = st.settings.lock().unwrap();
    let mut opts = s["agents"]["providers"][p.id()].clone();
    // a provider with a control pipe gets the relay-mail tools only when mail is on and an account is set up; set by the app, never the user
    let mut grants = agent_core::Grants::default();
    if p.caps().control && opts.is_object() { grants.mail = mail_on(&s); }
    // the account calls run on unless they say otherwise (spawn, limits): the active one
    if p.caps().accounts && opts.is_object() {
        opts["account"] = if opts["active"] == agents::MOST_ROOM { json!(roomy) } else { opts["active"].clone() };
        let mut list = opts["accounts"].as_array().cloned().unwrap_or_default();
        for d in recorded { if !list.iter().any(|a| a["dir"] == d.as_str()) { list.push(json!({"name": "", "dir": d})); } }
        opts["accounts"] = json!(list);
    }
    EnvBuf { home: home(), vault: s["vault"].as_str().unwrap_or("").into(), path: st.path.clone(), bin: agents::bin(&s, p, &home(), &st.path), pending: pending_dir(app), grants, opts }
}
/// Mentions (beta) is on: Settings › Mentions shows and the Slack client may run (Settings › Labs).
pub(crate) fn mentions_on(s: &Value) -> bool { s["experimental"]["mentions"] == true }
/// Automations (beta) is on: the Automations view shows and the scheduler fires (Settings › Labs).
/// Files is on: the Pages tab, a note as a page and what builds on it (Settings › General › Experimental). Team documents
/// keep syncing without it, so a Mac with it off never lets a workspace's notes go stale.
pub(crate) fn files_on(s: &Value) -> bool { s["experimental"]["files"] == true }
fn mail_on(s: &Value) -> bool { s["mail"]["on"] == true && !mail::accounts(&s["mail"]).is_empty() }
/// A conversation's provider: its session's, else the one asked for when switched on, else the default.
fn provider_of(st: &App, key: &str, asked: Option<&str>) -> &'static dyn AgentProvider {
    if let Some(s) = st.sids.lock().unwrap().get(key) { return agents::get_or_first(Some(&s.provider)); }
    let s = st.settings.lock().unwrap();
    asked.and_then(|a| agents::enabled(&s).into_iter().find(|p| p.id() == a)).unwrap_or_else(|| agents::get_or_first(Some(&agents::default_id(&s))))
}
/// The terminals a session opens in, by settings.terminal; "auto" takes the first one installed (Terminal always is).
const TERMINALS: [(&str, &str); 3] = [("iterm", "iTerm"), ("wezterm", "WezTerm"), ("terminal", "Terminal")];
fn app_path(app: &str) -> Option<PathBuf> {
    [format!("/Applications/{app}.app"), format!("{}/Applications/{app}.app", home()), format!("/System/Applications/Utilities/{app}.app")]
        .into_iter().map(PathBuf::from).find(|p| p.exists())
}
fn terminal_of(choice: &str, installed: impl Fn(&str) -> bool) -> &'static str {
    TERMINALS.iter().find(|(id, app)| if choice == "auto" { installed(app) } else { *id == choice }).map_or("terminal", |(id, _)| id)
}
/// Run a shell command in a new window of the terminal from the settings.
fn in_terminal(st: &App, cmd: &str) -> Result<(), String> {
    if cfg!(windows) { return pty::in_console(cmd, &st.path); }
    let choice = st.settings.lock().unwrap()["terminal"].as_str().unwrap_or("auto").to_string();
    let osa = |script: String| {
        let o = Command::new("/usr/bin/osascript").args(["-e", &script]).output().map_err(|e| e.to_string())?;
        if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
    };
    let q = serde_json::to_string(cmd).unwrap();
    match terminal_of(&choice, |app| app_path(app).is_some()) {
        "iterm" => osa(format!("tell application \"iTerm\"\n activate\n set w to (create window with default profile)\n tell current session of w to write text {q}\nend tell")),
        "wezterm" => {
            let bin = app_path("WezTerm").ok_or_else(|| trc_v("err.no_terminal", "WezTerm"))?.join("Contents/MacOS/wezterm");
            // a login shell: a GUI app's PATH has no `claude`. The shell stays after the command, as in iTerm
            let sh = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
            Command::new(bin).args(["start", "--", &sh, "-lc", &format!("{cmd}; exec {sh} -l")]).spawn().map(|_| ()).map_err(|e| e.to_string())
        }
        _ => osa(format!("tell application \"Terminal\"\n activate\n do script {q}\nend tell")),
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn send(app: AppHandle, project: String, text: String, images: Option<Vec<Value>>, name: Option<String>, fork: Option<String>,
        model: Option<String>, effort: Option<String>, provider: Option<String>, mail: Option<bool>, told: Option<String>, context: Option<String>, machine: Option<String>, about: Option<String>, vault: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || session::send(&app, &app.state::<App>(), session::Msg { project, text, images, name, fork, model, effort, provider, mail, told, context, machine, about, vault }))
        .await.map_err(|e| e.to_string())?
}

/// `/btw <question>`: a side question for a conversation (session::side_question). Same arguments as `send`; `id` comes
/// back on the `side_answer` event, `history` the earlier `{question, response}` pairs of the aside.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn side_question(app: AppHandle, project: String, question: String, id: String, history: Value, name: Option<String>,
        model: Option<String>, effort: Option<String>, provider: Option<String>, machine: Option<String>, about: Option<String>, vault: Option<String>) -> Result<(), String> {
    let msg = session::Msg { project, text: question, images: None, name, fork: None, model, effort, provider, mail: None, told: None, context: None, machine, about, vault };
    tauri::async_runtime::spawn_blocking(move || session::side_question(&app, &app.state::<App>(), msg, &id, &history)).await.map_err(|e| e.to_string())?
}

/// Off the main thread: a worker on a work machine is stopped over the network.
#[tauri::command]
async fn stop(app: AppHandle, project: String) { tauri::async_runtime::spawn_blocking(move || session::stop(&app, &app.state::<App>(), &project)).await.ok(); }

/// Stop one of a conversation's background tasks, or ask what it printed (the answer is the agent event `task_output`).
#[tauri::command(async)]
fn task_stop(state: State<App>, project: String, task: String) -> Result<(), String> { session::task_line(&state, &project, |p| p.stop_task(&task)) }
#[tauri::command(async)]
fn task_output(state: State<App>, project: String, task: String) -> Result<(), String> { session::task_line(&state, &project, |p| p.task_output(&task)) }
/// Remote Control for a conversation: continue it from claude.ai or the phone (`on`), or stop that.
#[tauri::command(async)]
fn remote_control(state: State<App>, project: String, on: bool) -> Result<(), String> { session::remote_control(&state, &project, on) }

/// The orchestrator's workers, oldest first (orch.rs).
#[tauri::command]
fn orch_workers(app: AppHandle) -> Vec<orch::Worker> { orch::load(&app) }
#[tauri::command]
async fn orch_stop(app: AppHandle, key: String) -> bool { tauri::async_runtime::spawn_blocking(move || orch::stop(&app, &key)).await.unwrap_or(false) }
/// The board pipeline (webview: application/pipeline): start a worker on a ticket, write to one, read its PR, and
/// note what it did on the board. Off the main thread: git fetch, push and gh go over the network.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn orch_dispatch_ticket(app: AppHandle, title: String, task: String, project: String, repos: Vec<orch::RepoIn>, base: Option<String>, into: Option<String>, model: Option<String>, ticket: Value, validate: Option<orch::Validate>, plan: Option<bool>, skill: Option<String>) -> Result<orch::Worker, String> {
    let trim = |b: Option<String>| b.map(|b| b.trim().to_string()).filter(|b| !b.is_empty());
    let (base, into) = (trim(base), trim(into));
    tauri::async_runtime::spawn_blocking(move || orch::dispatch_ticket(&app, title, task, project, model, orch::Pipe { repos, base, into, ticket, validate: validate.unwrap_or_default(), plan: plan.unwrap_or(false), skill: skill.unwrap_or_default() })).await.map_err(|e| e.to_string())?
}
/// The checkouts a project's board pipeline builds in, as {slug, path} by slug: the project's linked repos that have a
/// checkout on this Mac (as the Git drawer finds them), and `extra`, checkouts picked by hand, each in place of the one
/// found for its repo (a later one wins). One without a GitHub origin is left out: it could get no PR.
#[tauri::command]
fn pipeline_repos(state: State<'_, App>, project: String, extra: Option<Vec<String>>) -> Result<Vec<Value>, String> {
    let vault = need_vault(&state)?;
    let linked = repo_projects(&vault);
    let mut found: HashMap<String, String> = repo_checkouts(&vault).into_iter().filter(|(r, _)| linked.get(r).is_some_and(|p| p == &project)).map(|(r, (d, _))| (r, d)).collect();
    for e in extra.unwrap_or_default() { if let Some(r) = gh_repo(&e) { found.insert(r, e); } }
    let mut out: Vec<(String, String)> = found.into_iter().collect();
    out.sort();
    Ok(out.into_iter().map(|(slug, path)| json!({"slug": slug, "path": path})).collect())
}
/// The GCP projects and locations a project's Terraform points Cloud Build at, read from the same checkouts as its
/// pipeline (integration_cloudbuild::detect): what Settings › Projects offers to link.
#[tauri::command]
async fn cloudbuild_detect(state: State<'_, App>, project: String, extra: Option<Vec<String>>) -> Result<Value, String> {
    let dirs: Vec<String> = pipeline_repos(state, project, extra)?.iter().filter_map(|r| r["path"].as_str().map(String::from)).collect();
    tauri::async_runtime::spawn_blocking(move || integration_cloudbuild::detect::detect(&dirs)).await.map_err(|e| e.to_string())
}
#[tauri::command]
async fn orch_message(app: AppHandle, key: String, text: String, task: Option<String>, read: Option<i64>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        // the new task first: the round this message starts is reviewed against it
        if let Some(t) = task { orch::retask(&app, &key, t)?; }
        orch::pipe_message(&app, &key, &text)?;
        if let Some(at) = read { orch::set_pr_read(&app, &key, at); }
        Ok(())
    }).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn orch_answer(app: AppHandle, key: String, answer: String) -> Result<Option<orch::Worker>, String> {
    tauri::async_runtime::spawn_blocking(move || orch::set_answer(&app, &key, answer)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn orch_ask_report(app: AppHandle, key: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || orch::ask_report(&app, &key)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn orch_restart(app: AppHandle, key: String) -> Result<orch::Worker, String> {
    tauri::async_runtime::spawn_blocking(move || orch::restart(&app, &key)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn orch_pr(app: AppHandle, key: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || orch::pr_status(&app, &key)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
fn orch_board(app: AppHandle, key: String, mark: String) -> Option<orch::Worker> { orch::set_board(&app, &key, mark) }
#[tauri::command]
async fn orch_adopt(app: AppHandle, key: String) -> Result<Option<orch::Worker>, String> {
    tauri::async_runtime::spawn_blocking(move || orch::adopt(&app, &key)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn orch_republish(app: AppHandle, key: String) -> Result<orch::Worker, String> {
    tauri::async_runtime::spawn_blocking(move || orch::republish(&app, &key)).await.map_err(|e| e.to_string())?
}
/// The runner's digest into a pipeline's conversation (orch.rs pipe_say).
#[tauri::command]
fn orch_pipe_say(app: AppHandle, project: String, text: String) -> Result<(), String> { orch::pipe_say(&app, &project, &text) }
/// The orchestrator's conversation starts over, its workers run on (orch.rs forget).
#[tauri::command]
fn orch_reset(app: AppHandle) { orch::forget(&app, orch::COORD) }
/// A pipeline's conversation starts over with the pipeline as it is now (orch.rs pipe_reset).
#[tauri::command]
fn orch_pipe_reset(app: AppHandle, project: String, text: String) -> Result<(), String> { orch::pipe_reset(&app, &project, &text) }

/// A conversation closes: remove the worktrees it made that are safe to remove (see worktrees::remove). The ones
/// kept stay linked, a next close tries again. Returns {removed, kept}.
#[tauri::command]
async fn drop_worktrees(app: AppHandle, state: State<'_, App>, project: String) -> Result<Value, String> {
    // one another conversation lists too stays for that one
    let paths = worktrees::own(&state.worktrees.lock().unwrap(), &project);
    let path = state.path.clone();
    let (removed, kept) = tauri::async_runtime::spawn_blocking(move || worktrees::remove(&paths, &path)).await.map_err(|e| e.to_string())?;
    let mut w = state.worktrees.lock().unwrap();
    if kept.is_empty() { w.remove(&project); } else { w.insert(project, kept.clone()); }
    save_worktrees(&app, &w);
    Ok(json!({"removed": removed, "kept": kept.len()}))
}

/// Conversation `to` goes on from `from` on another agent: the worktrees that one made become both's (worktrees::share).
#[tauri::command]
fn share_worktrees(app: AppHandle, state: State<'_, App>, from: String, to: String) -> Vec<String> {
    let mut w = state.worktrees.lock().unwrap();
    let shared = worktrees::share(&mut w, &from, &to);
    if !shared.is_empty() { save_worktrees(&app, &w); }
    shared
}

/// The checkouts the Git drawer shows for a project and may run git in (git.rs), as (top, made by the conversation):
/// the project's linked repos that have a checkout on this Mac, and the worktrees conversation `made` lists. Never the
/// vault itself: its git backup (vaultsync.rs) commits there on its own, a second commit button would race it.
fn git_tops(vault: &str, project: &str, made: &[String], path: &str) -> Vec<(String, bool)> {
    let linked = repo_projects(vault);
    let skip = git::top_of(vault, path);
    let mut out: Vec<(String, bool)> = repo_checkouts(vault).into_iter().filter(|(r, _)| linked.get(r).is_some_and(|p| p == project))
        .filter_map(|(_, (d, _))| git::top_of(&d, path).map(|t| (t, false)))
        .chain(made.iter().filter_map(|p| git::top_of(p, path).map(|t| (t, true))))
        .filter(|(t, _)| skip.as_ref() != Some(t)).collect();
    out.sort();
    out.dedup_by(|a, b| a.0 == b.0);
    out
}
/// What git_tops needs from the state, to run off the main thread.
/// The drawers' context for a project open in conversation `key`: its vault and its name there (a shared vault's
/// project by its key), the worktrees that conversation made, the PATH. A project of a vault gone: no vault, no repos.
fn git_ctx(state: &App, key: &str, project: &str) -> (String, String, Vec<String>, String) {
    let (v, name) = project_home(state, project).unwrap_or_default();
    (v, name, state.worktrees.lock().unwrap().get(key).cloned().unwrap_or_default(), state.path.clone())
}
/// `repo` when it is one of git_tops, else an error: the webview never picks a directory of its own.
fn git_allowed(vault: &str, project: &str, made: &[String], path: &str, repo: &str) -> Result<String, String> {
    git_tops(vault, project, made, path).into_iter().map(|t| t.0).find(|t| t == repo).ok_or_else(|| format!("{repo} is not a repo of {project}"))
}
/// The Git drawer's repos for a project, open in conversation `key` (git::status each, `made` when that conversation
/// made the worktree). A repo git cannot read comes with its `err`.
#[tauri::command]
async fn git_repos(state: State<'_, App>, key: String, project: String) -> Result<Value, String> {
    let (v, project, made, path) = git_ctx(&state, &key, &project);
    tauri::async_runtime::spawn_blocking(move || {
        Value::Array(git_tops(&v, &project, &made, &path).into_iter().map(|(t, m)| {
            let mut s = git::status(&t, &path).unwrap_or_else(|e| json!({"repo": t, "name": t.rsplit('/').next(), "branch": "", "files": [], "err": e}));
            s["made"] = json!(m);
            s
        }).collect())
    }).await.map_err(|e| e.to_string())
}
/// Stage (`on`) or unstage files of a project's repo.
#[tauri::command]
async fn git_stage(state: State<'_, App>, key: String, project: String, repo: String, paths: Vec<String>, on: bool) -> Result<(), String> {
    let (v, project, made, path) = git_ctx(&state, &key, &project);
    tauri::async_runtime::spawn_blocking(move || git::stage(&git_allowed(&v, &project, &made, &path, &repo)?, &paths, on, &path)).await.map_err(|e| e.to_string())?
}
/// Throw away one file's changes in a project's repo, the drawer asked first.
#[tauri::command]
async fn git_discard(state: State<'_, App>, key: String, project: String, repo: String, path: String) -> Result<(), String> {
    let (v, project, made, env) = git_ctx(&state, &key, &project);
    tauri::async_runtime::spawn_blocking(move || git::discard(&git_allowed(&v, &project, &made, &env, &repo)?, &path, &env)).await.map_err(|e| e.to_string())?
}
/// The newest commits of a project's repo for the drawer's log: its branch and upstream, or every branch (`all`).
#[tauri::command]
async fn git_log(state: State<'_, App>, key: String, project: String, repo: String, all: bool) -> Result<Value, String> {
    let (v, project, made, path) = git_ctx(&state, &key, &project);
    tauri::async_runtime::spawn_blocking(move || git::log(&git_allowed(&v, &project, &made, &path, &repo)?, all, 200, &path)).await.map_err(|e| e.to_string())?
}
/// One commit of a project's repo with its files and their diffs, for the log's commit window.
#[tauri::command]
async fn git_show(state: State<'_, App>, key: String, project: String, repo: String, hash: String) -> Result<Value, String> {
    let (v, project, made, path) = git_ctx(&state, &key, &project);
    tauri::async_runtime::spawn_blocking(move || git::show(&git_allowed(&v, &project, &made, &path, &repo)?, &hash, &path)).await.map_err(|e| e.to_string())?
}
/// The Files drawer's roots for a project, {vault, roots: [{label, path, vault}]}: its code folders from the vault's
/// index, then its folder in the vault.
pub(crate) fn file_roots_of(state: &App, project: &str) -> Value {
    // the project's own vault and its name there; a project of a vault gone shows nothing, never the main vault
    let Ok((v, name)) = project_home(state, project) else { return json!({"vault": "", "roots": []}) };
    let idx = brain(&v).and_then(|b| fs::read_to_string(format!("{b}/index/repos.json")).ok());
    explorer::roots(&v, idx, &name)
}
fn root_paths(roots: &Value) -> Vec<String> {
    roots["roots"].as_array().map(|a| a.iter().filter_map(|r| r["path"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}
#[tauri::command]
async fn file_roots(state: State<'_, App>, project: String) -> Result<Value, String> {
    need_vault(&state)?;
    Ok(file_roots_of(&state, &project))
}
/// A folder of the project's roots, its entries.
#[tauri::command]
async fn list_dir(state: State<'_, App>, project: String, path: String) -> Result<Value, String> {
    need_vault(&state)?;
    let (roots, env) = (root_paths(&file_roots_of(&state, &project)), state.path.clone());
    tauri::async_runtime::spawn_blocking(move || explorer::list(&roots, &path, &env)).await.map_err(|e| e.to_string())?
}
/// A text file of the project's roots, "binary" for one to open in its own app.
#[tauri::command]
async fn read_file_text(state: State<'_, App>, project: String, path: String) -> Result<String, String> {
    need_vault(&state)?;
    let roots = root_paths(&file_roots_of(&state, &project));
    tauri::async_runtime::spawn_blocking(move || explorer::read(&roots, &path)).await.map_err(|e| e.to_string())?
}
/// Pull a project's repo from its upstream, fast-forward only.
#[tauri::command]
async fn git_pull(state: State<'_, App>, key: String, project: String, repo: String) -> Result<(), String> {
    let (v, project, made, path) = git_ctx(&state, &key, &project);
    tauri::async_runtime::spawn_blocking(move || git::pull(&git_allowed(&v, &project, &made, &path, &repo)?, &path)).await.map_err(|e| e.to_string())?
}
/// Push the branch of a project's repo.
#[tauri::command]
async fn git_push(state: State<'_, App>, key: String, project: String, repo: String) -> Result<(), String> {
    let (v, project, made, path) = git_ctx(&state, &key, &project);
    tauri::async_runtime::spawn_blocking(move || git::push(&git_allowed(&v, &project, &made, &path, &repo)?, &path)).await.map_err(|e| e.to_string())?
}
/// Commit what is staged in a project's repo.
#[tauri::command]
async fn git_commit(state: State<'_, App>, key: String, project: String, repo: String, message: String) -> Result<(), String> {
    let (v, project, made, path) = git_ctx(&state, &key, &project);
    tauri::async_runtime::spawn_blocking(move || git::commit(&git_allowed(&v, &project, &made, &path, &repo)?, &message, &path)).await.map_err(|e| e.to_string())?
}

/// A short title for a new conversation, from its provider or else the first switched-on one that can.
/// Async, so the wait (~5 s for Claude) never blocks the window.
#[tauri::command]
async fn ai_title(app: AppHandle, state: State<'_, App>, text: String, provider: Option<String>) -> Result<String, String> {
    let p = {
        let on = agents::enabled(&state.settings.lock().unwrap());
        provider.as_deref().and_then(|a| on.iter().copied().find(|p| p.id() == a && p.caps().title)).or_else(|| on.iter().copied().find(|p| p.caps().title))
    };
    let p = p.ok_or_else(|| trc("err.no_agent"))?;
    // on the account a new conversation gets now (Haiku: no model window of its own)
    let mut eb = env_of(&app, &state, p);
    if p.caps().accounts { eb.opts["account"] = json!(account_of(&state, p, "", "haiku")); }
    tauri::async_runtime::spawn_blocking(move || p.title(&eb.env(), &text)).await.map_err(|e| e.to_string())?
}

/// A text written by the agent from `text` and an instruction (`system`): one call on the subscription, without tools,
/// settings, MCP or a transcript, so third-party text in it (a mail) can make it do nothing but write. Today's mail
/// composer drafts and rewrites replies with it; the user edits the result before it is saved anywhere.
#[tauri::command]
async fn ai_write(app: AppHandle, system: String, text: String, provider: Option<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || write_blocking(&app, provider.as_deref(), &system, &text)).await.map_err(|e| e.to_string())?
}
/// A read-only review in the checkout `dir` (AgentProvider::review), the same provider pick as write_blocking.
/// Err("unsupported") when that provider has no review: the caller falls back to write.
pub(crate) fn review_blocking(app: &AppHandle, provider: Option<&str>, dir: &str, system: &str, text: &str) -> Result<String, String> {
    let state = app.state::<App>();
    let p = {
        let on = agents::enabled(&state.settings.lock().unwrap());
        provider.and_then(|a| on.iter().copied().find(|p| p.id() == a && p.caps().write)).or_else(|| on.iter().copied().find(|p| p.caps().write))
    };
    let p = p.ok_or_else(|| trc("err.no_agent"))?;
    let mut eb = env_of(app, &state, p);
    if p.caps().accounts { eb.opts["account"] = json!(account_of(&state, p, "", "")); }
    p.review(&eb.env(), dir, system, text)
}
/// ai_write for Rust callers, blocking: the asked provider when it is on and can write,
/// else the first switched-on one that can.
pub(crate) fn write_blocking(app: &AppHandle, provider: Option<&str>, system: &str, text: &str) -> Result<String, String> {
    let state = app.state::<App>();
    let p = {
        let on = agents::enabled(&state.settings.lock().unwrap());
        provider.and_then(|a| on.iter().copied().find(|p| p.id() == a && p.caps().write)).or_else(|| on.iter().copied().find(|p| p.caps().write))
    };
    let p = p.ok_or_else(|| trc("err.no_agent"))?;
    let mut eb = env_of(app, &state, p);
    if p.caps().accounts { eb.opts["account"] = json!(account_of(&state, p, "", "sonnet")); }
    p.write(&eb.env(), system, text)
}

/// One of a conversation's files to show or open here: the path itself when the conversation runs on this Mac, else
/// fetched from the work machine it runs on into the cache (only files its history names, agent_core::files). Errors:
/// "offline", "too big", "not found".
#[tauri::command]
async fn file_fetch(app: AppHandle, state: State<'_, App>, project: String, path: String) -> Result<String, String> {
    let bound = state.machines.bind_of(&project).and_then(|b| Some((machines::Machines::find(&state.settings.lock().unwrap(), &b.machine)?, b)));
    let Some((m, b)) = bound else {
        return if std::path::Path::new(&path).exists() { Ok(path) } else { Err("not found".into()) };
    };
    let sid = state.sids.lock().unwrap().get(&project).map(|s| s.sid.clone()).ok_or("not found")?;
    let (c, cache) = (state.machines.client(&m), app.path().app_cache_dir().map_err(|e| e.to_string())?);
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = c.file_get(None, &sid, &b.cwd, &path).map_err(agent_core::files::why)?;
        agent_core::files::keep(&cache, &path, &bytes).map(|p| p.to_string_lossy().into_owned())
    }).await.map_err(|e| e.to_string())?
}

/// Past messages of a conversation, as agent events, read from the same transcript the terminal uses.
#[tauri::command]
async fn history(app: AppHandle, state: State<'_, App>, project: String) -> Result<Value, String> {
    let Some(s) = state.sids.lock().unwrap().get(&project).cloned() else { return Ok(json!([])) };
    let p = agents::get_or_first(Some(&s.provider));
    // a work machine's conversation: its transcript is there
    if let Some((m, b)) = state.machines.bind_of(&project).and_then(|b| Some((machines::Machines::find(&state.settings.lock().unwrap(), &b.machine)?, b))) {
        let c = state.machines.client(&m);
        return tauri::async_runtime::spawn_blocking(move || c.history(&s.sid, 0, &b.cwd).map(|(items, _)| items)).await.map_err(|e| e.to_string())?;
    }
    Ok(json!(p.history(&in_vault(env_of(&app, &state, p), s.vault.clone()).env(), &s.sid, 0).0))
}

/// Moves a conversation between this Mac and a work machine (`to`: "" this Mac, else a machine id), between two turns:
/// its agent stops, its transcript goes along with the vault's paths rewritten (machines::rewrite), and the next
/// message resumes the session there. One whose agent ties sessions to an account (Codex) only moves where that same account is
/// signed in. A conversation that read mail stays on this Mac. What is only on one side (work
/// not committed in a repo there) does not move: back to this Mac, a repo there of the project it is `about` with work
/// not pushed is refused first (machine_git::before_move), until `choice` says to push it or to move anyway. Background
/// tasks still running refuse it too (session::tasks_in_the_way), until `stop_tasks`: they are stopped, and the agent
/// hears which with its next message there.
#[tauri::command]
async fn move_conversation(app: AppHandle, key: String, to: String, mail: bool, about: Option<String>, choice: Option<String>, stop_tasks: Option<bool>) -> Result<(), String> {
    let stop_tasks = stop_tasks.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || move_to(&app, &key, &to, mail, about.as_deref(), choice.as_deref(), stop_tasks)).await.map_err(|e| e.to_string())?
}
fn move_to(app: &AppHandle, key: &str, to: &str, mail: bool, about: Option<&str>, choice: Option<&str>, stop_tasks: bool) -> Result<(), String> {
    let state = app.state::<App>();
    let sess = state.sids.lock().unwrap().get(key).cloned().ok_or_else(|| trc("err.move_no_session"))?;
    let p = agents::get(&sess.provider).ok().filter(|p| p.caps().remote).ok_or_else(|| trc("err.move_not"))?;
    let from = state.machines.bind_of(key);
    if from.as_ref().map_or("", |b| b.machine.as_str()) == to { return Ok(()); }
    if machines::Machines::find(&state.settings.lock().unwrap(), to).is_some_and(|m| machines::shared_only(&m)) { return Err(trc("err.machine_shared_only")); }
    state.starts.wait(key);
    {
        let procs = state.procs.lock().unwrap();
        let x = procs.get(key);
        if !to.is_empty() && (mail || x.is_some_and(|x| x.tainted)) { return Err(trc("err.machine_mail")); }
        if !to.is_empty() && !sess.vault.is_empty() { return Err(trc("err.machine_shared_vault")); }
        let card = pending::list(&pending_dir(app)).into_iter().chain(state.machines.pending()).any(|c| c["project"] == key);
        if x.is_some_and(|x| x.turns.busy()) || card { return Err(trc("err.move_busy")); }
        session::tasks_in_the_way(x.map_or(&[], |x| x.tasks.live()), stop_tasks)?;
    }
    let settings = state.settings.lock().unwrap().clone();
    let vault = need_vault(&state)?;
    let find = |id: &str| machines::Machines::find(&settings, id).ok_or_else(|| trc("err.no_machine"));
    let up = |m: &Value| state.machines.info(m).map_err(|e| trc_v("err.machine_down", &format!("{}: {e}", m["name"].as_str().unwrap_or(""))));
    // this Mac's transcript folder for the session, on the account it was recorded on
    let on = |account: &str| { let mut eb = in_vault(env_of(app, &state, p), sess.vault.clone()); eb.opts["account"] = json!(account); eb };
    let mut account = session::here(&sess.account).to_string();
    // no memory of its own: nothing to rewrite on either side
    let memory = p.memory_dir(&env_of(app, &state, p).env());
    let roots_there = |i: &relay_remote::proto::Info| { let mut r = machines::roots_on(i); if memory.is_none() { r[1].clear(); } r };
    let mac = [vault.clone(), memory.clone().unwrap_or_default()];
    // work in a repo there stays there: asked about (or pushed) while the agent still runs, so nothing changed yet
    if let (Some(b), true, Some(a)) = (&from, to.is_empty(), about) {
        let m = find(&b.machine)?;
        machine_git::before_move(&state.machines.client(&m), &m, &up(&m)?, &machine_git::project_repos(&vault, a), choice)?;
    }
    // the login there and here, before anything stops: back on this Mac it is the one of the accounts here that is the same
    if !p.caps().switches {
        let there = |id: &str| {
            let m = find(id)?;
            up(&m)?;
            state.machines.client(&m).session_owner(p.id()).map_err(|e| if e.contains("unknown request") { trc("err.move_old_server") } else { e })
        };
        let mine = |a: &str| p.session_owner(&on(a).env());
        let left = from.as_ref().map(|b| b.machine.as_str());
        let same = match left {
            None => mine(&account)? == there(to)?,
            Some(a) if to.is_empty() => {
                let owner = there(a)?;
                agents::accounts(&settings, p).into_iter().find(|a| mine(a).is_ok_and(|o| o == owner)).map(|a| account = a).is_some()
            }
            Some(a) => there(a)? == there(to)?,
        };
        if !same {
            let other = find(if to.is_empty() { left.unwrap_or("") } else { to })?;
            return Err(trc_v("err.move_other_login", other["name"].as_str().unwrap_or("")));
        }
    }
    // the agent stops first, so the transcript is complete; a failed move leaves the conversation where it was
    let stopped = session::stop_for_move(&state, key, std::time::Duration::from_secs(3));
    let mut there = "the user's Mac".to_string();
    let (data, roots) = match &from {
        None => (p.read_session(&on(&account).env(), &sess.sid)?, mac.clone()),
        Some(b) => { let m = find(&b.machine)?; let info = up(&m)?; (state.machines.client(&m).session_get(p.id(), &sess.sid)?, roots_there(&info)) }
    };
    let text = String::from_utf8(data).map_err(|_| "transcript: not UTF-8".to_string())?;
    if to.is_empty() {
        let text = machines::rewrite(&text, &roots, &mac);
        p.write_session(&on(&account).env(), &sess.sid, text.as_bytes())?;
        state.machines.unbind(key);
        // it stays with that login here
        if !p.caps().switches { let mut all = state.sids.lock().unwrap(); if let Some(s) = all.get_mut(key) { s.account = account.clone(); save_sids(app, &all); } }
    } else {
        let m = find(to)?;
        let info = up(&m)?;
        let cwd = machines::cwd_or_vault(String::new(), &info);
        let text = machines::rewrite(&text, &roots, &roots_there(&info));
        state.machines.client(&m).session_put(p.id(), key, &sess.sid, &cwd, text.as_bytes())?;
        state.machines.set_bind(key, machines::Bind { machine: to.into(), cwd });
        there = m["name"].as_str().unwrap_or(to).to_string();
    }
    if !stopped.is_empty() { session::leave_note(app, key, &session::stopped_note(&there, &stopped)); }
    Ok(())
}

/// Every conversation key the app has a session for (projects and general chats), with its provider.
#[tauri::command]
fn chats(state: State<App>) -> Vec<String> { state.sids.lock().unwrap().keys().cloned().collect() }
/// The provider per conversation key, for the composer's pick.
#[tauri::command]
fn chat_providers(state: State<App>) -> HashMap<String, String> { state.sids.lock().unwrap().iter().map(|(k, s)| (k.clone(), s.provider.clone())).collect() }

/// Sign a conversation's agent in on this Mac, on the account that conversation runs on: the CLI's own login, which
/// opens the browser and ends once signed in. A conversation on a work machine runs on that machine's login.
#[tauri::command]
async fn agent_login(app: AppHandle, state: State<'_, App>, key: String) -> Result<(), String> {
    if state.procs.lock().unwrap().get(&key).is_some_and(|x| x.remote) || state.machines.bind_of(&key).is_some() { return Err(trc("err.login_remote")); }
    let p = provider_of(&state, &key, None);
    let mut eb = env_of(&app, &state, p);
    eb.opts["account"] = json!(account_of(&state, p, &key, ""));
    let mut cmd = p.login(&eb.env()).ok_or_else(|| trc("err.login_manual"))?;
    let out = tauri::async_runtime::spawn_blocking(move || {
        let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        // ponytail: a login nobody finishes in the browser is given up after ten minutes, the CLI itself waits forever
        let until = std::time::Instant::now() + std::time::Duration::from_secs(600);
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? { return Ok(status.success()); }
            if std::time::Instant::now() > until { child.kill().ok(); child.wait().ok(); return Ok(false); }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }).await.map_err(|e| e.to_string())?;
    // the account's limits said "no login": forget them, so the next read (and auto-switch) sees it signed in
    state.limits.lock().unwrap().remove(&limit_key(p, eb.env().opt("account")));
    match out { Ok(true) => Ok(()), Ok(false) => Err(trc("err.login_failed")), Err(e) => Err(e) }
}

/// Session ids of the app's own conversations, so the sidebar does not list them twice.
#[tauri::command]
fn app_sids(state: State<App>) -> Vec<String> { state.sids.lock().unwrap().values().map(|s| s.sid.clone()).collect() }
/// Which provider and session each app conversation resumes, so the page can follow a turn it gets no events from.
#[tauri::command]
fn app_sessions(state: State<App>) -> Value {
    state.sids.lock().unwrap().iter().map(|(k, s)| (k.clone(), json!({"provider": s.provider, "sid": s.sid}))).collect()
}

/// Read-only history of any session in the vault, e.g. one that is open in the terminal, from byte offset `from`.
#[tauri::command]
async fn history_sid(app: AppHandle, sid: String, from: Option<u64>, provider: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || history_sid_now(&app, &app.state::<App>(), sid, from, provider)).await.map_err(|e| e.to_string())
}
fn history_sid_now(app: &AppHandle, state: &App, sid: String, from: Option<u64>, provider: Option<String>) -> Value {
    let p = agents::get_or_first(provider.as_deref());
    if !p.valid_session(&sid) { return json!({"items": [], "next": 0}); }
    // the vault of the conversation with this session, where its transcript is
    let v = state.sids.lock().unwrap().values().find(|s| s.sid == sid).map(|s| s.vault.clone()).unwrap_or_default();
    let (items, next) = p.history(&in_vault(env_of(app, state, p), v).env(), &sid, from.unwrap_or(0));
    json!({"items": items, "next": next})
}

/// When the user wrote in each of these sessions on `date` (YYYY-MM-DD, local day), in ms: the base of "Time from
/// sessions". An agent that keeps no session files and a work machine's sessions are not read; a session without that
/// day is left out.
#[tauri::command]
async fn activity(app: AppHandle, date: String, sessions: Vec<String>) -> Result<HashMap<String, Vec<i64>>, String> {
    use chrono::{Local, NaiveDate, TimeZone};
    let day = NaiveDate::parse_from_str(&date, "%Y-%m-%d").map_err(|e| e.to_string())?;
    let midnight = |d: NaiveDate| Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().map(|t| t.timestamp_millis());
    let from = midnight(day).ok_or("bad date")?;
    let to = day.succ_opt().and_then(midnight).ok_or("bad date")?; // the next local midnight, so a DST day is 23 or 25 hours
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        let known: HashMap<String, agents::Sess> = state.sids.lock().unwrap().values().map(|s| (s.sid.clone(), s.clone())).collect();
        sessions.into_iter().filter_map(|sid| {
            let s = known.get(&sid);
            let p = agents::get_or_first(s.map(|s| s.provider.as_str()));
            let eb = in_vault(env_of(&app, &state, p), s.map(|s| s.vault.clone()).unwrap_or_default());
            if !written_since(p, &eb.env(), &sid, from) { return None; }
            let at: Vec<i64> = p.user_times(&eb.env(), &sid).into_iter().filter(|t| (from..to).contains(t)).collect();
            (!at.is_empty()).then_some((sid, at))
        }).collect()
    }).await.map_err(|e| e.to_string())
}
/// Whether a session's transcript was written at or after `since` (ms): one that was not has nothing newer in it.
fn written_since(p: &dyn AgentProvider, env: &agent_core::Env, sid: &str, since: i64) -> bool {
    p.session_files(env, sid).first().and_then(|f| fs::metadata(f).and_then(|m| m.modified()).ok()?.duration_since(std::time::UNIX_EPOCH).ok())
        .is_some_and(|d| d.as_millis() as i64 >= since)
}

/// The provider and session id behind a conversation key: `t:…` for a terminal session, else the app's own.
fn sid_of(state: &App, key: &str) -> Option<(&'static dyn AgentProvider, String)> {
    agents::term_key(key).or_else(|| state.sids.lock().unwrap().get(key).map(|s| (agents::get_or_first(Some(&s.provider)), s.sid.clone())))
        .filter(|(p, s)| p.valid_session(s))
}

/// Delete's last step, once its Undo is gone: the files the conversation's agent keeps its session in go to the Trash, so
/// they can still come back from there. A terminal session, an agent without such files or a conversation on a work
/// machine keeps its transcript. The number of items moved.
#[tauri::command]
async fn trash_conversation(app: AppHandle, state: State<'_, App>, key: String) -> Result<usize, String> {
    let (index, gone) = (index_dir(&app), key.clone());
    if let Ok(Err(e)) = tauri::async_runtime::spawn_blocking(move || chatsearch::forget(&index, &gone)).await { eprintln!("chatsearch: {e}"); }
    let on_this_mac = state.sids.lock().unwrap().get(&key).map(|s| s.account.is_empty() || !session::here(&s.account).is_empty());
    if on_this_mac != Some(true) { return Ok(0); }
    let Some((p, sid)) = sid_of(&state, &key) else { return Ok(0) };
    let items = p.session_files(&env_for(&app, &state, p, &key).env(), &sid);
    tauri::async_runtime::spawn_blocking(move || {
        let mut moved = 0;
        for f in &items { if files::to_trash(f)? { moved += 1; } }
        Ok(moved)
    }).await.map_err(|e| e.to_string())?
}

/// Subagents per conversation key, only for keys that ever spawned one. Read from this Mac's transcripts: a
/// conversation that runs on a work machine has none here (those here are from before it moved, and ran no further).
#[tauri::command]
async fn subagents(app: AppHandle, keys: Vec<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || subagents_now(&app, &app.state::<App>(), keys)).await.map_err(|e| e.to_string())
}
fn subagents_now(app: &AppHandle, state: &App, keys: Vec<String>) -> Value {
    let mut out = serde_json::Map::new();
    for k in keys {
        let Some((p, sid)) = sid_of(state, &k).filter(|(p, _)| p.caps().subagents) else { continue };
        if state.machines.bind_of(&k).is_some() { continue; }
        let list = p.subagents(&env_for(app, state, p, &k).env(), &sid);
        if !list.is_empty() { out.insert(k, json!(list)); }
    }
    Value::Object(out)
}

/// A subagent's transcript from byte offset `from`, read-only: `{items, next}` like `history_sid`.
#[tauri::command]
fn agent_history(app: AppHandle, state: State<App>, key: String, id: String, from: Option<u64>) -> Value {
    let Some((p, sid)) = sid_of(&state, &key) else { return json!({"items": [], "next": 0}) };
    let (items, next) = p.agent_history(&env_for(&app, &state, p, &key).env(), &sid, &id, from.unwrap_or(0));
    json!({"items": items, "next": next})
}

/// The turns running in every conversation with an agent, 0 for one whose agent is being started. Asked every few
/// seconds and off the main thread: a write to an agent holds `procs` until its host answers, which froze the window.
#[tauri::command(async)]
fn running(state: State<App>) -> HashMap<String, u32> {
    let mut all: HashMap<String, u32> = state.starts.sending().into_iter().map(|key| (key, 0)).collect();
    all.extend(state.procs.lock().unwrap().iter().map(|(key, proc)| (key.clone(), proc.turns.count())));
    all
}

/// The open permission requests and questions of every provider.
#[tauri::command]
async fn pending(app: AppHandle) -> Result<Vec<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // the work machines' cards as their poller last saw them (machines.rs), after this Mac's own
        merge_cards(pending::list(&pending_dir(&app)), app.state::<App>().machines.pending())
    }).await.map_err(|e| e.to_string())
}
/// This Mac's cards, then the machines' ones it does not have yet. A conversation on a machine that the Mac follows has
/// each request twice, with different ids: the Mac's card from the stream and the server's from the lines it passes.
/// The same conversation and request id is the same card; the Mac's own one stays, it answers over the stream.
fn merge_cards(mut list: Vec<Value>, machines: Vec<Value>) -> Vec<Value> {
    for card in machines {
        let known = card["request_id"].is_string()
            && list.iter().any(|c| c["project"] == card["project"] && c["request_id"] == card["request_id"]);
        if !known { list.push(card); }
    }
    list
}

/// The user's decision. A provider that raised the request in its own protocol gets it over stdin.
#[tauri::command]
async fn answer(app: AppHandle, id: String, decision: Value) -> Result<(), String> {
    // a card on a work machine is answered over the network
    tauri::async_runtime::spawn_blocking(move || answer_from(&app, &app.state::<App>(), &id, &decision, slack::approve::Place::Relay)).await.map_err(|e| e.to_string())?
}
/// One answer at a time: the app and a Slack click on the same card, the first one wins (the second finds it taken).
static ANSWERING: Mutex<()> = Mutex::new(());
/// A decision from the app or from Slack (slack/approve.rs). Slack answers only a card still open on this Mac.
fn answer_from(app: &AppHandle, state: &App, id: &str, decision: &Value, place: slack::approve::Place) -> Result<(), String> {
    if !pending::valid_id(id) { return Err("bad id".into()); }
    let _one = ANSWERING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = pending_dir(app);
    let req = pending::read(&dir, id);
    if req.is_none() && place == slack::approve::Place::Slack { return Err("answered already".into()); }
    // a card of a work machine: its permission tool waits for the answer file there
    if req.is_none() {
        // no file here and no machine holds it: it was settled elsewhere, an answer file would only be left behind
        let Some(m) = state.machines.pending_owner(id).and_then(|m| machines::Machines::find(&state.settings.lock().unwrap(), &m)) else { return Err("answered already".into()) };
        state.machines.client(&m).answer(id, decision)?;
        state.machines.seen.lock().unwrap().values_mut().for_each(|s| s.pending.retain(|x| x["id"] != id));
        return Ok(());
    }
    match req.as_ref().filter(|r| r.relay) {
        Some(r) => {
            // a conversation followed through its host: the answer is a command, applied or refused with its reason. Without a
            // connection it is kept and sent when it is back, and the card stays open until the host's state drops it
            if let Some(link) = state.machines.link(&r.project) {
                let wait = if link.connected() { relay_remote::link::WAIT } else { std::time::Duration::ZERO };
                relay_remote::link::told(link.run(wait, "answer", json!({"id": id, "decision": decision}), false), relay_remote::link::NO_ANSWER)?;
            }
            // the line goes first: a failed write leaves the card open to answer again
            else if let Some(line) = agents::get(&r.provider)?.respond(r, decision) {
                let mut procs = state.procs.lock().unwrap();
                // no agent: its request died with it, so the card goes too, and the user hears that nothing took the answer
                let Some(x) = procs.get_mut(&r.project) else { pending::discard(&dir, id); return Err("the conversation is not running, so nothing received the answer".into()) };
                writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).map_err(|e| e.to_string())?;
            }
            pending::discard(&dir, id);
        }
        None => pending::answer(&dir, id, decision)?,
    }
    if let Some(r) = &req { state.machines.answered_here(&json!(r)); }
    slack::approve::settled(app, id, Some(decision["behavior"] == "allow"), place);
    Ok(())
}

/// Sessions the switched-on providers know about outside the app (terminal, background), each with its provider.
/// Not the ones this Mac's relay-server runs for other devices (This Mac as a machine): they are those devices'
/// conversations, their transcripts sealed in the mirror, so here they could only show as a terminal nobody can follow.
#[tauri::command]
async fn agents(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || agents_cached(&app, &app.state::<App>())).await.map_err(|e| e.to_string())
}
/// `agents_now` as it was within the last 2.5 s. The open terminal asks every 2 s and the sidebar and the snapshot ask
/// too, each ask runs ps and a process per provider. Holding the lock while it runs makes overlapping asks share it.
fn agents_cached(app: &AppHandle, state: &App) -> Value {
    static LAST: Mutex<Option<(std::time::Instant, Value)>> = Mutex::new(None);
    ttl_cached(&LAST, std::time::Duration::from_millis(2500), || agents_now(app, state))
}
fn ttl_cached(slot: &Mutex<Option<(std::time::Instant, Value)>>, ttl: std::time::Duration, make: impl FnOnce() -> Value) -> Value {
    let mut last = slot.lock().unwrap();
    if let Some((_, v)) = last.as_ref().filter(|(at, _)| at.elapsed() < ttl) { return v.clone(); }
    let v = make();
    *last = Some((std::time::Instant::now(), v.clone()));
    v
}
fn agents_now(app: &AppHandle, state: &App) -> Value {
    let on = agents::enabled(&state.settings.lock().unwrap());
    let server_work = host::work_dir();
    let ps = Command::new("/bin/ps").args(["-axo", "pid=,ppid=,command="]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let ours = apps_own(&ps, std::process::id() as i64);
    let mut out = vec![];
    for p in on.into_iter().filter(|p| p.caps().background) {
        for mut a in p.sessions(&env_of(app, state, p).env()) {
            if server_work.as_deref().is_some_and(|w| runs_for_server(&a, w)) { continue; }
            a["provider"] = json!(p.id());
            // the app's own process is listed before its session id reaches app_sids: marked, so the sidebar does not
            // show it as a terminal session meanwhile. It stays in the list, syncBusy reads its busy state after a restart.
            if a["pid"].as_i64().is_some_and(|pid| ours.contains(&pid)) { a["app"] = json!(true); }
            out.push(a);
        }
    }
    json!(out)
}
/// The pids whose parent is a `relay --broker` (the agents the app runs) or the app `me` itself (its one-shot jobs:
/// the vault capture forks a closed conversation, which otherwise lists as a terminal session), from
/// `ps -axo pid=,ppid=,command=`.
fn apps_own(ps: &str, me: i64) -> std::collections::HashSet<i64> {
    let rows: Vec<(i64, i64, bool)> = ps.lines().filter_map(|l| {
        let mut w = l.split_whitespace();
        Some((w.next()?.parse().ok()?, w.next()?.parse().ok()?, w.any(|x| x == "--broker")))
    }).collect();
    let brokers: std::collections::HashSet<i64> = rows.iter().filter(|r| r.2).map(|r| r.0).chain([me]).collect();
    rows.iter().filter(|r| brokers.contains(&r.1)).map(|r| r.0).collect()
}
// ponytail: by cwd, so a server conversation started in a repo outside the mirror still shows; its parent process
// (`relay --broker`) would catch that too
fn runs_for_server(agent: &Value, server_work: &std::path::Path) -> bool {
    agent["cwd"].as_str().is_some_and(|cwd| std::path::Path::new(cwd).starts_with(server_work))
}

/// The shell command that continues a conversation in a terminal, external or embedded (pty.rs). The app's own
/// process for it stops first, so two processes never write the same session.
/// `about`: the conversation's project, for one without a session yet, which runs in that project's vault. `vault`: the
/// vault picked for a general one without a session yet (session::send checks it the same way).
/// The caller holds the conversation (`starts`) and then `vault_gate` until the terminal runs: no agent starts for it
/// meanwhile, and a vault added meanwhile sees the terminal and stops it.
fn terminal_cmd(app: &AppHandle, state: &App, project: &str, session: Option<String>, name: Option<String>, about: Option<&str>, vault: Option<&str>) -> Result<String, String> {
    if let Some(b) = state.machines.bind_of(project) {
        let m = machines::Machines::find(&state.settings.lock().unwrap(), &b.machine).map(|m| m["name"].as_str().unwrap_or("").to_string()).unwrap_or_default();
        return Err(trc_v("err.machine_terminal", &m));
    }
    let old = state.procs.lock().unwrap().remove(project);
    if let Some(mut x) = old { x.child.kill().ok(); }
    need_vault(state)?;
    let p = provider_of(state, project, None);
    let mut eb = env_for(app, state, p, project);
    // a conversation without a session yet: its project's vault, else the one picked for it, as spawn picks it
    let started = state.sids.lock().unwrap().contains_key(project);
    let picked = policy::picked_vault(&state.settings.lock().unwrap(), vault)?;
    match (started, about, picked) {
        (false, Some(a), _) => eb.vault = project_home(state, a)?.0,
        (false, None, Some(v)) => eb.vault = v,
        _ => {}
    }
    // the terminal's claude gets the same fence as the conversation in Relay, and a shared vault only an agent that keeps
    // to it itself: a terminal's codex asks in the terminal, past Relay's guard (policy::guard)
    if eb.vault != need_vault(state)? && p.caps().fence != Fence::Own { return Err(trc("err.vault_agents")); }
    if policy::adding() { return Err(trc("err.vault_adding")); }
    fence_in(app, state, &mut eb);
    let sid = session.or_else(|| state.sids.lock().unwrap().get(project).map(|s| s.sid.clone()));
    sid.as_deref().and_then(|s| p.terminal(&eb.env(), Terminal::Resume(s)))
        .or_else(|| {
            let name = name.as_deref().unwrap_or(project);
            let name = if cfg!(windows) { pty::plain_name(name) } else { name.to_string() };
            p.terminal(&eb.env(), Terminal::New(&name))
        })
        .ok_or_else(|| trc_v("err.agent_terminal", p.name()))
}

/// Continue a conversation in iTerm.
#[tauri::command(async)]
fn open_terminal(app: AppHandle, state: State<App>, project: String, session: Option<String>, name: Option<String>, about: Option<String>, vault: Option<String>) -> Result<(), String> {
    let _start = state.starts.begin(&project);
    let _gate = state.vault_gate.lock().unwrap();
    let cmd = terminal_cmd(&app, &state, &project, session, name, about.as_deref(), vault.as_deref())?;
    in_terminal(&state, &cmd)
}

/// Background sessions of a provider (not started by the app): step into one in iTerm, or stop it.
#[tauri::command]
fn bg(app: AppHandle, state: State<App>, action: String, id: String, provider: Option<String>) -> Result<(), String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return Err("bad id".into()); }
    let p = agents::get_or_first(provider.as_deref());
    let eb = env_of(&app, &state, p);
    match action.as_str() {
        "stop" => p.stop_background(&eb.env(), &id),
        "attach" => in_terminal(&state, &p.terminal(&eb.env(), Terminal::Attach(&id)).ok_or_else(|| trc_v("err.agent_terminal", p.name()))?),
        _ => Err("unknown action".into()),
    }
}

/// A conversation's own account and limit rule, set from the composer's "…": `{account?, auto?}`, {} follows Settings › Agents.
#[tauri::command]
fn conversation_pin(state: State<'_, App>, key: String) -> Value { state.pins.lock().unwrap().get(&key).cloned().unwrap_or_else(|| json!({})) }
/// Sets it; the next message moves the conversation to the account, as auto-switch does. Only Settings' accounts, or
/// for a conversation on a work machine that machine's logins.
#[tauri::command]
fn set_conversation_pin(app: AppHandle, state: State<'_, App>, key: String, pin: Value) -> Result<(), String> {
    let list = match state.machines.bind_of(&key) {
        Some(b) => session::list_there(&state, &b.machine),
        None => agents::accounts(&state.settings.lock().unwrap(), agents::get(agents::FIRST)?),
    };
    let pin = agents::clean_pin(&pin, &list).ok_or_else(|| trc("err.agent_pin"))?;
    let mut pins = state.pins.lock().unwrap();
    if pin.as_object().is_some_and(|o| o.is_empty()) { pins.remove(&key); } else { pins.insert(key, pin); }
    save_pins(&app, &pins);
    Ok(())
}

/// How a conversation answers its own questions while nobody is there, for the composer's "…": `{mode, live}`, `mode` ""
/// (it asks the user) or one of pending::AUTO_MODES as its host last said, `live` whether it runs and so can be set.
/// The host keeps it (relay-remote's broker), not this Mac: it answers with every app closed, and a phone shows the same.
#[tauri::command]
fn conversation_answers(state: State<'_, App>, key: String) -> Value {
    json!({"mode": state.machines.autos.lock().unwrap().get(&key).cloned().unwrap_or_default(), "live": state.machines.link(&key).is_some()})
}
/// Sets it on the conversation's host, which answers a question that already waits at once. Only tool permissions
/// still come as cards. A command the host never confirmed is taken back, so nothing changes behind the user's back.
#[tauri::command]
async fn set_conversation_answers(app: AppHandle, key: String, mode: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        let link = state.machines.link(&key).ok_or_else(|| trc("err.answers_idle"))?;
        match link.run(relay_remote::link::WAIT, "auto", json!({"mode": mode}), true) {
            Some(relay_remote::link::rp::Outcome::Applied) => { state.machines.autos.lock().unwrap().insert(key, mode); Ok(()) }
            Some(relay_remote::link::rp::Outcome::Rejected(why)) => Err(if why == "unknown command" { trc("err.answers_old") } else { why }),
            None => Err(trc("err.answers_offline")),
        }
    }).await.map_err(|e| e.to_string())?
}

/// The account a conversation's next message runs on, for the composer's "…": `{account, email?, machine?, logins?}`,
/// `account` this Mac's config folder or a work machine's `@<id>:<folder>` as a pin takes it, `machine` the name of the
/// machine it is a login of, and `logins` that machine's logins to pick from: `{account, email?, limits?}`, its own first.
#[tauri::command]
fn conversation_account(state: State<'_, App>, key: String) -> Result<Value, String> {
    let account = account_of(&state, agents::get(agents::FIRST)?, &key, "sonnet");
    Ok(match session::machine_of(&account) {
        Some((id, dir)) => {
            let read = state.machines.accounts_of(id);
            let of = |d: &str| read.iter().find(|a| a["dir"].as_str().unwrap_or("") == d).cloned().unwrap_or_default();
            let logins: Vec<Value> = session::list_there(&state, id).into_iter().map(|a| {
                let l = of(session::machine_of(&a).map_or("", |(_, d)| d));
                json!({"account": a, "email": l["email"], "limits": l["limits"]})
            }).collect();
            let name = machines::Machines::find(&state.settings.lock().unwrap(), id).and_then(|m| m["name"].as_str().map(String::from));
            json!({"account": account, "email": of(dir)["email"], "machine": name.unwrap_or_else(|| id.to_string()), "logins": logins})
        }
        None => {
            let dir = if account.is_empty() { format!("{}/.claude", home()) } else { account.clone() };
            json!({"account": account, "email": agents::get(agents::FIRST)?.login_email(&home(), &dir)})
        }
    })
}

/// Every provider: switched on, detected (installed, version, logged in), capabilities, models and efforts.
#[tauri::command]
async fn agents_status(app: AppHandle, state: State<'_, App>) -> Result<Value, String> {
    let s = state.settings.lock().unwrap().clone();
    let bufs: Vec<_> = agents::PROVIDERS.iter().map(|p| (*p, env_of(&app, &state, *p))).collect();
    tauri::async_runtime::spawn_blocking(move || {
        let list: Vec<Value> = bufs.iter().map(|(p, eb)| json!({"id": p.id(), "name": p.name(), "on": s["agents"]["providers"][p.id()]["on"] == true,
            "caps": p.caps(), "textOnly": p.text_only_commands(), "detect": p.detect(&eb.env()), "models": p.models(), "efforts": p.efforts(), "bin": eb.bin, "defaultBin": p.default_bin(&eb.home)})).collect();
        json!({"default": agents::default_id(&s), "providers": list})
    }).await.map_err(|e| e.to_string())
}

/// Provider-specific discovery in the active vault; only commands executable by Relay are returned.
#[tauri::command]
async fn agent_commands(app: AppHandle, state: State<'_, App>, provider: String) -> Result<Value, String> {
    need_vault(&state)?;
    let p = agents::PROVIDERS.iter().copied().find(|p| p.id() == provider).ok_or("unknown provider")?;
    let eb = env_of(&app, &state, p);
    tauri::async_runtime::spawn_blocking(move || {
        let commands = p.commands(&eb.env());
        if commands.is_array() { commands } else { json!([]) }
    }).await.map_err(|e| e.to_string())
}

/// An action on a provider's MCP servers in the active vault (`caps.mcp`): its status, sign-in, reconnect or switch.
/// A sign-in opens the provider's page in the browser and answers when it is done (or after three minutes).
#[tauri::command]
async fn agent_mcp(app: AppHandle, state: State<'_, App>, provider: String, op: Value) -> Result<Value, String> {
    need_vault(&state)?;
    let p = agents::PROVIDERS.iter().copied().find(|p| p.id() == provider).ok_or("unknown provider")?;
    let eb = env_of(&app, &state, p);
    tauri::async_runtime::spawn_blocking(move || {
        p.mcp(&eb.env(), &op, &|url| { if url.starts_with("https://") { tauri_plugin_opener::open_url(url, None::<&str>).ok(); } })
    }).await.map_err(|e| e.to_string())?
}

/// An action on a provider's plugins and marketplaces in the active vault (Claude Code: `claude plugin`), answered with
/// the lists after it. A change is picked up by the running conversations right away (the same reload as Cmd-K's).
#[tauri::command]
async fn agent_plugins(app: AppHandle, state: State<'_, App>, provider: String, op: Value) -> Result<Value, String> {
    need_vault(&state)?;
    let p = agents::PROVIDERS.iter().copied().find(|p| p.id() == provider).ok_or("unknown provider")?;
    let eb = env_of(&app, &state, p);
    let mut lists = tauri::async_runtime::spawn_blocking(move || p.plugins(&eb.env(), &op)).await.map_err(|e| e.to_string())??;
    if lists["changed"] == true { session::reload_all(&state); }
    lists.as_object_mut().map(|o| o.remove("changed"));
    Ok(lists)
}

/// The skills of a provider in the active vault, with where each comes from (Settings › Agents).
#[tauri::command]
async fn agent_skills(app: AppHandle, state: State<'_, App>, provider: String) -> Result<Value, String> {
    need_vault(&state)?;
    let p = agents::PROVIDERS.iter().copied().find(|p| p.id() == provider).ok_or("unknown provider")?;
    let eb = env_of(&app, &state, p);
    tauri::async_runtime::spawn_blocking(move || {
        let skills = p.skills(&eb.env());
        if skills.is_array() { skills } else { json!([]) }
    }).await.map_err(|e| e.to_string())
}

/// A running conversation picks up changed skills and plugins; false when none runs (the next start reads them).
#[tauri::command(async)]
fn agent_reload(state: State<App>, project: String) -> Result<bool, String> { session::reload(&state, &project) }

/// Token usage per switched-on provider and over all of them, and what their tool calls did in the vault. `today`
/// and `week` are the local starts of the day and the week, in ms. Each provider reads only what its logs gained
/// since the last call.
#[tauri::command]
async fn usage_tokens(app: AppHandle, state: State<'_, App>, today: i64, week: i64) -> Result<Value, String> {
    let on = agents::enabled(&state.settings.lock().unwrap());
    let bufs: Vec<_> = on.into_iter().map(|p| (p, env_of(&app, &state, p))).collect();
    // the app's own conversations by their key, so the UI can show their title
    let keys: HashMap<(String, String), String> = state.sids.lock().unwrap().iter().map(|(k, s)| ((s.provider.clone(), s.sid.clone()), k.clone())).collect();
    let vault = vault(&state);
    // the work machines that answered the poller last
    let remote: Vec<_> = {
        let (settings, seen) = (state.settings.lock().unwrap(), state.machines.seen.lock().unwrap());
        machines::runners(&settings).filter(|m| m["id"].as_str().and_then(|id| seen.get(id)).is_some_and(|s| s.info.is_some() && s.error.is_none()))
            .map(|m| state.machines.client(m)).collect()
    };
    tauri::async_runtime::spawn_blocking(move || {
        let since = usage::now_ms() - usage::KEEP_MS;
        let (mut all, mut touches) = (vec![], vec![]);
        let providers: Vec<Value> = bufs.iter().map(|(p, eb)| {
            let mut recs = p.usage(&eb.env(), since);
            if p.caps().remote { recs = with_remote(recs, p.id(), &remote, since); }
            let mut v = usage::aggregate(&recs, today, week);
            for s in v["sessions"].as_array_mut().into_iter().flatten() {
                if let Some(k) = s["sid"].as_str().and_then(|sid| keys.get(&(p.id().to_string(), sid.to_string()))) { s["key"] = json!(k); }
            }
            v["provider"] = json!(p.id());
            all.extend(recs);
            touches.extend(p.vault_touches(&eb.env(), since));
            v
        }).collect();
        let total = usage::aggregate(&all, today, week);
        json!({"providers": providers, "today": total["today"], "week": total["week"], "vault": usage::vault_activity(&touches, &vault, today, week)})
    }).await.map_err(|e| e.to_string())
}

/// This Mac's records of an agent and the machines' of this device's conversations there. A conversation that moved has
/// its transcript on both sides, the same message counts once. A machine that fails (or predates `usage`) adds none.
fn with_remote(mut recs: Vec<usage::Record>, agent: &str, remote: &[relay_remote::client::Client], since: i64) -> Vec<usage::Record> {
    let key = |r: &usage::Record| (r.session.clone(), r.at, r.input, r.output);
    let mut seen: HashSet<_> = recs.iter().map(key).collect();
    for c in remote {
        // a server from before it ran others answers with Claude's
        if agent != agents::FIRST && !c.info().is_ok_and(|i| i.agents.contains_key(agent)) { continue; }
        let Ok(v) = c.call(json!({"op": "usage", "provider": agent, "since": since})) else { continue };
        let got: Vec<usage::Record> = serde_json::from_value(v["records"].clone()).unwrap_or_default();
        recs.extend(got.into_iter().filter(|r| seen.insert(key(r))));
    }
    recs
}

/// The plan or rate limits of every switched-on provider that has them, each at most once a minute.
#[tauri::command]
async fn usage_limits(app: AppHandle, state: State<'_, App>) -> Result<Value, String> {
    let on: Vec<_> = agents::enabled(&state.settings.lock().unwrap()).into_iter().filter(|p| p.caps().limits).collect();
    let mut out = vec![];
    for p in on {
        // every account's, so auto-switch knows which are used up; the view shows the one a new conversation gets
        let (list, names) = {
            let s = state.settings.lock().unwrap();
            let c = &s["agents"]["providers"][p.id()];
            let names: HashMap<String, String> = c["accounts"].as_array().into_iter().flatten()
                .filter_map(|a| Some((a["dir"].as_str()?.to_string(), a["name"].as_str()?.to_string()))).collect();
            (agents::accounts(&s, p), names)
        };
        let mut accounts = vec![];
        for acct in &list {
            let k = limit_key(p, acct);
            let cached = state.limits.lock().unwrap().get(&k).filter(|(at, _)| usage::now_ms() - at < 60_000).map(|(_, v)| v.clone());
            let v = match cached {
                Some(v) => v,
                None => {
                    let mut eb = env_of(&app, &state, p);
                    if p.caps().accounts { eb.opts["account"] = json!(acct); }
                    let v = tauri::async_runtime::spawn_blocking(move || p.limits(&eb.env()).json()).await.unwrap_or_else(|_| json!({"ok": false, "reason": "unavailable"}));
                    state.limits.lock().unwrap().insert(k.clone(), (usage::now_ms(), v.clone()));
                    // limits that read again: a refused turn no longer counts, unless a window is still full
                    if v["ok"] == true { state.spent.lock().unwrap().remove(&k); }
                    v
                }
            };
            accounts.push(json!({"dir": acct, "name": names.get(acct), "limits": v}));
        }
        let now = account_of(&state, p, "", "");
        let shown = accounts.iter().find(|a| a["dir"] == now.as_str()).unwrap_or(&accounts[0])["limits"].clone();
        out.push(json!({"provider": p.id(), "limits": shown, "active": now, "accounts": if list.len() > 1 { json!(accounts) } else { json!(null) }}));
    }
    Ok(json!(out))
}

/// The page's own colour scheme, set on the web view alone (the theme switch, src/infrastructure/window.ts): WebKit
/// repaints the page while the window, and the sidebar material with it, keeps the old one until setTheme.
/// None hands the web view back to the window's appearance. Resolves once it is set.
#[tauri::command]
async fn webview_theme(webview: tauri::Webview, theme: Option<String>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let (done, set) = tokio::sync::oneshot::channel();
        webview
            .with_webview(move |w| {
                use objc2_app_kit::{NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSView};
                // SAFETY: inner() is the WKWebView, an NSView, and this runs on the main thread
                let view = unsafe { &*w.inner().cast::<NSView>() };
                let name = theme.map(|t| unsafe { if t == "dark" { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } });
                view.setAppearance(name.and_then(NSAppearance::appearanceNamed).as_deref());
                let _ = done.send(());
            })
            .map_err(|e| e.to_string())?;
        set.await.map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (webview, theme);
    Ok(())
}

/// The saved settings: vault, projects (icon, label) and session overrides.
#[tauri::command]
fn get_settings(state: State<App>) -> Value { state.settings.lock().unwrap().clone() }

/// What a window changed between `base`, the settings it had, and `next`, on top of `now`: everything it left alone
/// stays as it was saved meanwhile (the other window, a sign-in, a pairing).
/// shortcut: a list changed on both sides becomes the window's, merge lists by id when that loses something.
fn merged(base: &Value, next: Value, now: &Value) -> Value {
    if next == *base { return now.clone(); }
    let (Value::Object(b), Value::Object(n), Value::Object(have)) = (base, &next, now) else { return next };
    let mut out = have.clone();
    out.retain(|k, _| n.contains_key(k) || !b.contains_key(k));
    for (k, v) in n {
        if b.get(k) == Some(v) { continue; }
        let v = match have.get(k) { Some(cur) => merged(b.get(k).unwrap_or(&json!({})), v.clone(), cur), None => v.clone() };
        out.insert(k.clone(), v);
    }
    Value::Object(out)
}

/// Validate, save and activate a window's change to the settings: `settings` as it wants them, made from `base`, the
/// ones it had (`merged`). Returns what was saved.
#[tauri::command]
fn set_settings(app: AppHandle, state: State<App>, settings: Value, base: Value) -> Result<Value, String> {
    let from = state.settings.lock().unwrap().clone();
    let mut settings = merged(&base, settings, &from);
    // a machine for shared vaults only stays one, whatever the window sends (machine_pair): only Forget and pairing it
    // again changes that. Which ones this Mac keeps as a vault admin (`auto`) is the app's word too (shared_vaults::keepers).
    let only: Vec<Value> = state.settings.lock().unwrap()["machines"].as_array().into_iter().flatten().filter(|m| machines::shared_only(m)).map(|m| m["id"].clone()).collect();
    let auto: Vec<Value> = state.settings.lock().unwrap()["machines"].as_array().into_iter().flatten().filter(|m| m["auto"] == true).map(|m| m["id"].clone()).collect();
    for m in settings["machines"].as_array_mut().into_iter().flatten() {
        if only.contains(&m["id"]) { m["sharedOnly"] = json!(true); }
        if auto.contains(&m["id"]) { m["auto"] = json!(true); } else if let Some(o) = m.as_object_mut() { o.remove("auto"); }
    }
    let mut s = norm(settings);
    let lang = ui_lang_of(&s);
    // the vault by its real path, with its full mapping stored, so the file shows what the app uses
    let v = vault::canon(s["vault"].as_str().unwrap());
    if v.is_empty() { return Err(tr(lang, "err.no_vault_set")); }
    s["vault"] = json!(v);
    // a mapping edited in Settings comes in as vaults[v]; it goes to the vault's .relay/config.json, not here
    let map = if s["vaults"][&v].is_object() { vault::merge(&json!({}), &s["vaults"][&v]) } else { vault_map(&s, &v) };
    if vault::status(&v, &map)["ok"] != true { return Err(tr_v(lang, "err.no_vault", &v)); }
    relay_config::set_paths(&v, &map).map_err(|e| format!(".relay/config.json: {e}"))?;
    s["vaults"].as_object_mut().unwrap().remove(&v);
    // extra vaults by their real path, each usable, the main vault and doubles left out
    // the shared vaults are this app's to write (shared_vaults.rs): what the window sends back is ignored
    s["sharedVaults"] = state.settings.lock().unwrap()["sharedVaults"].clone();
    s["teams"] = state.settings.lock().unwrap()["teams"].clone();
    s["slack"] = state.settings.lock().unwrap()["slack"].clone(); // the Slack workspace is slack.rs's to write
    let shared: Vec<String> = shared_vaults::list(&s).into_iter().map(|x| x.folder).collect();
    if !policy::fenceable(&v, cfg!(windows)) { return Err(tr_v(lang, "err.unfenceable_vault", &v)); }
    // the main vault may not hold a shared vault's folder or lie inside one either
    if let Some(o) = shared.iter().find(|o| policy::nested(&v, o)) { return Err(tr_v(lang, "err.nested_vault", &format!("{v}, {o}"))); }
    let protected = { let p = agents::get("claude").ok(); p.map(|p| policy::protected(&app, &env_of(&app, &state, p))).unwrap_or_default() };
    let mut extra: Vec<String> = vec![];
    for e in own_extra(&s).iter().map(|e| vault::canon(e)) {
        if shared.contains(&e) || e.is_empty() || e == v || extra.contains(&e) { continue; }
        if vault::status(&e, &vault_map(&s, &e))["ok"] != true { return Err(tr_v(lang, "err.no_vault", &e)); }
        let others: Vec<String> = std::iter::once(v.clone()).chain(extra.iter().cloned()).chain(shared.iter().cloned()).collect();
        policy::check_folder(&e, &others, &protected, false)?;
        extra.push(e);
    }
    // a folder added: the conversations running now were fenced without it, asked here and stopped at the write below
    let added = extra.iter().any(|e| !own_extra(&state.settings.lock().unwrap()).contains(e));
    let _adding = if added { Some(policy::may_add_vault(&app)?) } else { None };
    s["extraVaults"] = json!(extra);
    for (name, p) in s["projects"].as_object().unwrap() {
        let ok = p.as_object().is_some_and(|o| o.iter().all(|(k, x)| match (k.as_str(), x.as_str()) {
            ("icon", Some(t)) => t.chars().count() <= 4,
            ("label", Some(t)) => t.chars().count() <= 60,
            ("img", Some(t)) => t.len() <= 200_000 && t.strip_prefix("data:image/png;base64,").is_some_and(|b| b.chars().all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c))),
            _ => false,
        }));
        if !ok { return Err(tr_v(lang, "err.project", name)); }
    }
    for (sid, t) in s["overrides"].as_object().unwrap() {
        if sid.is_empty() || !sid.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c) || c == '-') || !(t.is_string() || t.is_null()) {
            return Err(tr_v(lang, "err.override", sid));
        }
    }
    // the provider checks answer in the language being saved
    let was = ui_lang_of(&state.settings.lock().unwrap());
    set_cur_lang(lang);
    if let Err(e) = providers::check(&s).and_then(|_| agents::check(&s)).and_then(|_| plugins::check(&s)) { set_cur_lang(was); return Err(e); }
    let owners: Vec<&str> = s["github"]["owners"].as_str().unwrap().split([' ', ',']).filter(|o| !o.is_empty()).collect();
    if owners.len() > 10 || !owners.iter().all(|o| o.len() <= 39 && o.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) {
        return Err(tr(lang, "err.gh_owners"));
    }
    if !mail_settings_ok(&s["mail"]) { return Err(tr(lang, "err.mail_account")); }
    // all checked: a folder added stops the agents here under the vault lock, held until the new list is in
    let _gate = added.then(|| policy::hold_for_vault(&app));
    // the shared vaults as they are now, read, written and set under one lock: a join or leave meanwhile stays
    let (relang, rekey, mentions) = {
        let mut cur = state.settings.lock().unwrap();
        s = merged(&from, s, &cur); // and anything else saved while this was checked
        s["sharedVaults"] = cur["sharedVaults"].clone();
        s["teams"] = cur["teams"].clone();
        s["slack"] = cur["slack"].clone();
        shared_vaults::keepers(&mut s);
        relay_remote::sync::write_atomic(&data_dir(&app).join("settings.json"), serde_json::to_string_pretty(&s).unwrap().as_bytes(), None).map_err(|e| e.to_string())?;
        let changed = (ui_lang_of(&cur) != lang, cur["shortcuts"] != s["shortcuts"], mentions_on(&cur) != mentions_on(&s) || cur["slackHub"] != s["slackHub"]);
        *cur = s.clone();
        changes::AUTO_KEEP.store(s["autoKeepChanges"] == true, std::sync::atomic::Ordering::Relaxed);
        changed
    };
    app.emit("settings-changed", &s).ok(); // the main window follows a change made in the settings window
    plugins::sync(&app); // a plugin switched off or removed stops
    if mentions { slack::start(&app); } // Mentions switched on or off in Labs, or own app ↔ team bot: the Slack client follows
    anywhere::apply(&app); // the shortcut follows Settings › Voice
    set_cur_lang(lang);
    tray::refresh(&app); // another vault or language
    if relang || rekey { refresh_menu(&app); } // the menu bar follows a new language or shortcut right away
    if relang { // and the settings window title the language
        if let Some(w) = app.get_webview_window("settings") { w.set_title(&tr(lang, "settings.title")).ok(); }
    }
    Ok(s)
}

/// At most 5 valid accounts, no email twice, and the sidebar account "" or one of them. `mail` is normalized.
fn mail_settings_ok(mail: &Value) -> bool {
    let accts = mail["accounts"].as_array().unwrap();
    let emails: Vec<&str> = accts.iter().filter_map(|a| a["email"].as_str()).collect();
    let unique = emails.iter().enumerate().all(|(i, e)| !emails[..i].iter().any(|x| x.eq_ignore_ascii_case(e)));
    let cur = mail["account"].as_str().unwrap();
    accts.len() <= 5 && accts.iter().all(mail::valid_account) && unique && (cur.is_empty() || emails.contains(&cur))
}

// ---------- Board providers (providers.rs): token in the keychain, config in settings.integrations.<id>.

/// Whether the provider is switched on, its config complete and a token in the keychain.
#[tauri::command]
fn integration_status(state: State<App>, provider: String) -> Result<bool, String> {
    let p = providers::get(&provider)?;
    let cfg = state.settings.lock().unwrap()["integrations"][p.id].clone();
    if p.id == "notion" { return Ok(cfg["on"] == true && notion::connected(&cfg)); }
    Ok(cfg["on"] == true && (p.ready)(&cfg) && providers::token(p).is_some())
}
/// Whether a token for the provider is in the keychain, for the settings window (Notion: one of its workspaces').
#[tauri::command]
fn integration_has_token(state: State<App>, provider: String) -> Result<bool, String> {
    let p = providers::get(&provider)?;
    if p.id == "notion" { return Ok(notion::connected(&state.settings.lock().unwrap()["integrations"]["notion"])); }
    Ok(providers::token(p).is_some())
}

/// A Notion workspace from its integration's token: checked with Notion, the token into the keychain, `{ id, name }` back
/// for the settings to list. The settings window saves the list itself.
#[tauri::command]
async fn notion_add(state: State<'_, App>, token: String) -> Result<Value, String> {
    let cfg = state.settings.lock().unwrap()["integrations"]["notion"].clone();
    tauri::async_runtime::spawn_blocking(move || notion::add(&cfg, &token)).await.map_err(|e| e.to_string())?
}
/// Forget a Notion workspace's token.
#[tauri::command]
fn notion_remove(id: String) -> Result<(), String> { notion::remove(&id) }
/// Keep the user's Notion OAuth connection (client id and secret, both "" to forget it); whether one is kept.
#[tauri::command]
fn notion_oauth_client(client_id: Option<String>, client_secret: Option<String>) -> Result<bool, String> {
    if let (Some(i), Some(s)) = (client_id, client_secret) { notion::set_client(&i, &s)?; }
    Ok(notion::has_client())
}
/// Sign in with Notion: its authorize page in the browser. Notion comes back on relay://notion/callback (`notion_signed_in`).
#[tauri::command]
fn notion_oauth_start() -> Result<(), String> {
    tauri_plugin_opener::open_url(notion::authorize_url()?, None::<&str>).map_err(|e| e.to_string())
}
/// Notion came back from a sign-in: the token kept, the workspace in the settings (replacing one with the same id) and
/// Notion on, then `notion-signed-in` for the settings window with the workspace's name or why it failed.
fn notion_signed_in(app: &AppHandle, url: String) {
    let app = app.clone();
    std::thread::spawn(move || {
        let done = notion::finish(&url).and_then(|w| {
            let state = app.state::<App>();
            let mut s = state.settings.lock().unwrap();
            let mut next = s.clone();
            let cfg = &mut next["integrations"]["notion"];
            let mut list: Vec<Value> = cfg["workspaces"].as_array().cloned().unwrap_or_default();
            list.retain(|x| x["id"] != w["id"]);
            list.push(w.clone());
            (cfg["workspaces"], cfg["on"]) = (Value::Array(list), json!(true));
            save_settings(&app, &next)?;
            *s = next;
            Ok(w)
        });
        app.emit("notion-signed-in", match done { Ok(w) => json!({ "ok": true, "name": w["name"] }), Err(e) => json!({ "ok": false, "error": e }) }).ok();
    });
}

/// Save one of the provider's secrets (`account`, "token" when absent), or remove it with "": without an
/// account "" removes them all. The main window follows, it shows a board only with every secret there.
#[tauri::command]
fn integration_token(app: AppHandle, state: State<App>, provider: String, token: String, account: Option<String>) -> Result<(), String> {
    let p = providers::get(&provider)?;
    match account {
        None if token.trim().is_empty() => for a in p.secrets { providers::set_token(p, a, "")?; },
        a => providers::set_token(p, a.as_deref().unwrap_or("token"), token.trim())?,
    }
    // a token exchanged for the old client is not this client's
    if p.id == "aikido" { aikido::forget(); }
    app.emit("settings-changed", state.settings.lock().unwrap().clone()).ok();
    Ok(())
}

/// One API call for a provider, only the ones its `url` allows. Async, so the network wait stays off the main thread.
#[tauri::command]
async fn integration_call(state: State<'_, App>, provider: String, method: String, path: String, body: Option<Value>, workspace: Option<String>) -> Result<Value, String> {
    let p = providers::get(&provider)?;
    let cfg = state.settings.lock().unwrap()["integrations"][p.id].clone();
    // Cloud Build has no keychain entry, its secret is gcloud's access token; Aikido's keychain entry is a client that is
    // exchanged for an access token (aikido.rs), only for a call the allowlist lets through
    let shell = (p.id == "cloudbuild").then(|| state.path.clone());
    tauri::async_runtime::spawn_blocking(move || match shell {
        Some(shell) => providers::call_with(p, &cfg, &method, &path, body, &[gcloud::token(&shell)?]),
        None if p.id == "aikido" => {
            if !(p.ready)(&cfg) { return Err(board_core::t(p.text, p.not_ready)); }
            (p.url)(&cfg, &method, &path, &body).ok_or_else(|| trc_v("err.call", p.name))?;
            providers::call_with(p, &cfg, &method, &path, body, &[aikido::token(&cfg)?])
        }
        // the token of the workspace the call names, else the first one's
        None if p.id == "notion" => notion::call(&cfg, workspace.as_deref(), &method, &path, body),
        None => providers::call(p, &cfg, &method, &path, body),
    }).await.map_err(|e| e.to_string())?
}

/// A file for a provider's storage (providers::upload), from the webview as base64. 50 MB at most.
#[tauri::command]
async fn integration_upload(provider: String, url: String, fields: serde_json::Map<String, Value>, name: String, mime: String, data: String) -> Result<String, String> {
    use base64::Engine;
    let p = providers::get(&provider)?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
    if bytes.len() > 50_000_000 { return Err(format!("{name}: > 50 MB")); }
    tauri::async_runtime::spawn_blocking(move || providers::upload(p, &url, &fields, &name, &mime, &bytes)).await.map_err(|e| e.to_string())?
}

/// A picture's preview for a card panel (providers::thumb), as a data URL.
#[tauri::command]
async fn integration_thumb(provider: String, url: String) -> Result<String, String> {
    let p = providers::get(&provider)?;
    tauri::async_runtime::spawn_blocking(move || providers::thumb(p, &url)).await.map_err(|e| e.to_string())?
}

/// A picture at full size in Relay's viewer window, one window that each picture reuses. Only a URL the provider's
/// `original` allows. The window loads the tracker's page as a browser would: its login once, then the picture. A
/// remote page gets no IPC, and no capability names this window.
#[tauri::command]
fn open_viewer(app: AppHandle, provider: String, url: String, name: String) -> Result<(), String> {
    let p = providers::get(&provider)?;
    let url = providers::original(p, &url)?;
    if let Some(w) = app.get_webview_window("viewer") {
        w.navigate(url).map_err(|e| e.to_string())?;
        w.set_title(&name).ok();
        w.set_focus().ok();
        return Ok(());
    }
    tauri::WebviewWindowBuilder::new(&app, "viewer", tauri::WebviewUrl::External(url))
        .title(name).inner_size(1000.0, 760.0).min_inner_size(320.0, 240.0).build().map_err(|e| e.to_string())?;
    Ok(())
}

/// A ticket's pictures saved on this Mac for an agent, which cannot open the tracker's links (Productive's originals
/// want its login, the API token gets the login page). Fetched with the cookies of the login in the viewer window
/// (every webview shares one cookie store). The paths of the ones that came; the rest stays a link in the brief.
#[tauri::command]
async fn ticket_pictures(app: AppHandle, provider: String, files: Vec<(String, String)>) -> Result<Vec<String>, String> {
    let p = providers::get(&provider)?;
    let w = app.get_webview_window("main").ok_or("no main window")?;
    // the whole store, filtered per site by providers::jar; read off the main thread (an async command)
    let all: Vec<_> = w.cookies().map_err(|e| e.to_string())?.into_iter()
        .map(|c| (c.domain().unwrap_or_default().to_string(), c.path().unwrap_or("/").to_string(), c.secure().unwrap_or(false), c.name().to_string(), c.value().to_string()))
        .collect();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = std::env::temp_dir().join("relay-ticket-pictures");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(files.into_iter().filter_map(|(name, url)| {
            let host = providers::original(p, &url).ok()?.host_str()?.to_string();
            let (mime, bytes) = providers::original_bytes(p, &url, &providers::jar(&host, all.clone()))
                .map_err(|e| eprintln!("ticket picture {name}: {e}")).ok()?;
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            url.hash(&mut h);
            let ext = mime.trim_start_matches("image/");
            let stem: String = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s).chars().take(80)
                .map(|c| if c.is_alphanumeric() || "-_()".contains(c) { c } else { '_' }).collect();
            let path = dir.join(format!("{:x}-{stem}.{ext}", h.finish()));
            fs::write(&path, bytes).ok()?;
            Some(path.display().to_string())
        }).collect())
    }).await.map_err(|e| e.to_string())?
}

/// A board provider's credentials from Claude Code's MCP config (board_core::from_claude): ~/.claude.json for the user
/// and for the vault as a project, and the vault's .mcp.json.
fn claude_creds(state: &App, p: &providers::Provider) -> Option<(Vec<(String, String)>, serde_json::Map<String, Value>)> {
    let cfg: Value = crate::util::read_json(format!("{}/.claude.json", home()));
    let v = vault(state);
    let mcp: Value = crate::util::read_json(format!("{v}/.mcp.json"));
    board_core::from_claude(p, &cfg, &v, &mcp)
}
/// Whether the provider can take its credentials from Claude Code, and whether Claude Code has them; the settings
/// window offers the import when it finds them for an integration that is not set up.
#[tauri::command]
fn integration_mcp(state: State<App>, provider: String) -> Result<Value, String> {
    let p = providers::get(&provider)?;
    Ok(json!({"supported": p.mcp.is_some(), "found": p.mcp.is_some() && claude_creds(&state, p).is_some()}))
}
/// Take the credentials over: the secrets into the keychain, the config fields back for the settings window to save.
#[tauri::command]
fn integration_import(state: State<App>, provider: String) -> Result<Value, String> {
    let p = providers::get(&provider)?;
    let (secrets, fields) = claude_creds(&state, p).ok_or_else(|| trc_v("err.no_import", p.name))?;
    for (account, value) in &secrets { providers::set_token(p, account, value)?; }
    Ok(Value::Object(fields))
}

// ---------- GitHub: pull requests through the gh CLI and its own login, so no token in the app.
// Read-only. The search queries are built here from the settings, the webview only asks for the list.

/// A binary from the login-shell PATH: an app started from the Finder does not have /opt/homebrew/bin.
fn in_path(state: &App, name: &str) -> Option<String> { agent_core::which(name, &state.path) }
/// gh from the login-shell PATH: an app started from the Finder does not have /opt/homebrew/bin.
fn gh(state: &App, args: &[&str]) -> Result<String, String> {
    let bin = in_path(state, "gh").ok_or_else(|| trc("err.no_gh"))?;
    let o = Command::new(bin).args(args).env("PATH", &state.path).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if o.status.success() { return Ok(String::from_utf8_lossy(&o.stdout).into_owned()); }
    let e = String::from_utf8_lossy(&o.stderr);
    Err(if e.contains("auth login") { trc("err.gh_login") } else { format!("gh: {}", e.trim()) })
}
/// repo -> vault project: the `repos` of the vault's .relay/config.json, then its brain's index/repos.json.
fn repo_projects(vault: &str) -> HashMap<String, String> {
    let mut out: HashMap<String, String> = repo_index(vault).into_iter().collect();
    if let Some(r) = relay_config::load(vault).and_then(|c| c["repos"].as_object().cloned()) {
        // GitHub names are case-insensitive and the PRs are looked up lowercased: "a2a-Bicycle-leasing/x" matches too
        out.extend(r.into_iter().filter_map(|(k, v)| Some((k.to_lowercase(), v.as_str()?.to_string()))));
    }
    out.retain(|_, p| !p.is_empty()); // "" in the config: unlinked on purpose
    out
}
/// repo -> note name, from the brain's index/repos.json.
fn repo_index(vault: &str) -> HashMap<String, String> { repo_checkouts(vault).into_iter().map(|(r, (_, n))| (r, n)).collect() }
/// repo -> its checkout on this Mac and the note it belongs to, from the brain's index/repos.json.
fn repo_checkouts(vault: &str) -> HashMap<String, (String, String)> {
    let Some(idx) = brain(vault).and_then(|b| fs::read_to_string(format!("{b}/index/repos.json")).ok())
        .and_then(|s| serde_json::from_str::<serde_json::Map<String, Value>>(&s).ok()) else { return HashMap::new() };
    let named: Vec<(String, String)> = idx.iter().filter_map(|(d, n)| Some((d.clone(), n.as_str()?.rsplit('/').next()?.trim_end_matches(".md").to_string()))).collect();
    checkouts_in(&named)
}
/// An entry is a checkout or a folder of checkouts, a checkout listed by itself wins over the same one found inside a
/// listed folder.
fn checkouts_in(named: &[(String, String)]) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    for (d, n) in named { if let Some(r) = gh_repo(d) { out.insert(r, (d.clone(), n.clone())); } }
    // two levels down, not into a checkout: web-projecten keeps its sites in repos/<site>
    fn scan(d: &str, depth: u8, n: &str, out: &mut HashMap<String, (String, String)>) {
        if let Some(r) = gh_repo(d) { out.entry(r).or_insert_with(|| (d.to_string(), n.to_string())); return; }
        if depth == 0 { return; }
        for e in fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
            scan(&e.path().to_string_lossy(), depth - 1, n, out);
        }
    }
    for (d, n) in named { if gh_repo(d).is_none() { scan(d, 2, n, &mut out); } }
    out
}

// ---------- the Pages graph and Recent: the notes of the vault and the other workspaces (related.rs, touches.rs)

/// Where the note indexes live, one file per folder. The single related.db of older versions goes.
fn index_dir(app: &AppHandle) -> PathBuf {
    let d = data_dir(app);
    fs::remove_file(d.join("related.db")).ok();
    d.join("index")
}
/// The folders Pages shows: the vault, then the other workspaces, canonical. Nothing else is read.
fn note_roots(state: &App) -> Result<Vec<String>, String> {
    let mut roots = vec![vault::canon(&need_vault(state)?)];
    roots.extend(extra_vaults(&state.settings.lock().unwrap()).iter().map(|e| vault::canon(e)));
    Ok(roots)
}
/// Every note of a workspace's folder and the links between them (related::graph), with the folder canonical.
#[tauri::command]
async fn notes_graph(app: AppHandle, state: State<'_, App>, folder: String) -> Result<Value, String> {
    let root = vault::canon(&folder);
    if !note_roots(&state)?.contains(&root) { return Err("not a workspace of this Mac".into()); }
    let dir = index_dir(&app);
    let mut graph = tauri::async_runtime::spawn_blocking({ let root = root.clone(); move || related::graph(&dir, &root) }).await.map_err(|e| e.to_string())??;
    graph["root"] = json!(root);
    Ok(graph)
}
/// ⌘K over a workspace's notes (related::find): {names, content} for a typed query with its `type:`, `in:` and `#tag`.
/// An empty query only brings the index up to date, so the first real one is fast.
#[tauri::command]
async fn find_notes(app: AppHandle, state: State<'_, App>, folder: String, query: String) -> Result<Value, String> {
    let root = vault::canon(&folder);
    if !note_roots(&state)?.contains(&root) { return Err("not a workspace of this Mac".into()); }
    let dir = index_dir(&app);
    tauri::async_runtime::spawn_blocking(move || related::find(&dir, &root, &query)).await.map_err(|e| e.to_string())?
}
/// The conversations of `keys` in which `query` was said (chatsearch::search), best first. One that runs on a work machine
/// has its transcript there and is not found. An empty query only brings the index up to date.
#[tauri::command]
async fn search_chats(app: AppHandle, query: String, keys: Vec<String>) -> Result<Vec<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        let all: Vec<(String, agents::Sess)> = state.sids.lock().unwrap().iter().map(|(k, s)| (k.clone(), s.clone())).collect();
        let here: Vec<_> = all.into_iter()
            .filter(|(k, s)| (s.account.is_empty() || !session::here(&s.account).is_empty()) && state.machines.bind_of(k).is_none())
            .filter_map(|(k, s)| agents::get(&s.provider).ok().filter(|p| p.valid_session(&s.sid)).map(|p| (k, s, p))).collect();
        // one Env per agent and workspace: building it goes over every session
        let mut envs: HashMap<(&str, &str), EnvBuf> = HashMap::new();
        for (_, s, p) in &here { envs.entry((&s.provider, &s.vault)).or_insert_with(|| in_vault(env_of(&app, &state, *p), s.vault.clone())); }
        let read = |i: usize, from: u64| { let (_, s, p) = &here[i]; p.history(&envs[&(s.provider.as_str(), s.vault.as_str())].env(), &s.sid, from) };
        let sessions: Vec<chatsearch::Session> = here.iter().map(|(k, s, _)| (k.clone(), s.sid.clone())).collect();
        chatsearch::search(&index_dir(&app), &sessions, &read, &query, &keys, 100)
    }).await.map_err(|e| e.to_string())?
}
/// When each note of a workspace last changed, {path: seconds}, for a folder sorted by modified.
#[tauri::command]
async fn note_times(app: AppHandle, state: State<'_, App>, folder: String) -> Result<Value, String> {
    let root = vault::canon(&folder);
    if !note_roots(&state)?.contains(&root) { return Err("not a workspace of this Mac".into()); }
    let dir = index_dir(&app);
    tauri::async_runtime::spawn_blocking(move || related::times(&dir, &root)).await.map_err(|e| e.to_string())?
}
/// The notes of a workspace with an `icon:`, {path: icon}, for the Pages tree's rows (related::icons).
#[tauri::command]
async fn note_icons(app: AppHandle, state: State<'_, App>, folder: String) -> Result<Value, String> {
    let root = vault::canon(&folder);
    if !note_roots(&state)?.contains(&root) { return Err("not a workspace of this Mac".into()); }
    let dir = index_dir(&app);
    tauri::async_runtime::spawn_blocking(move || related::icons(&dir, &root)).await.map_err(|e| e.to_string())?
}
/// The templates New ▸ offers in a workspace (templates.rs).
#[tauri::command]
fn note_templates(state: State<App>, workspace: String) -> Result<Vec<String>, String> {
    Ok(templates::list(&vault::canon(&workspace_side(&state, &workspace)?.1.vault)))
}
/// A new note from a template, in its type's home or in `folder`, with `about:` and `context:` from where it was asked
/// for; a non-empty `title` names it. Returns its path relative to the workspace.
#[tauri::command]
async fn new_from_template(app: AppHandle, state: State<'_, App>, workspace: String, template: String, folder: String, about: String, context: String, title: String) -> Result<String, String> {
    let (s, side) = workspace_side(&state, &workspace)?;
    on_files(move || {
        let note = templates::create(std::path::Path::new(&vault::canon(&side.vault)), &template, &folder, &about, &context, &title, &today())?;
        reindex(&app, &s, &side);
        Ok(note)
    }).await
}
/// Today's note of a workspace: the one that is there, else made from the Daily template. Its path relative to the workspace.
#[tauri::command]
async fn daily_note(app: AppHandle, state: State<'_, App>, workspace: String) -> Result<String, String> {
    let (s, side) = workspace_side(&state, &workspace)?;
    on_files(move || {
        let note = templates::daily(std::path::Path::new(&vault::canon(&side.vault)), &today())?;
        reindex(&app, &s, &side);
        Ok(note)
    }).await
}
/// The notes pinned above Recent in a workspace's Pages (`.relay/config.json`).
#[tauri::command]
fn favourites(state: State<App>, workspace: String) -> Result<Vec<String>, String> {
    Ok(relay_config::favourites(&vault::canon(&workspace_side(&state, &workspace)?.1.vault)))
}
/// The pinned notes replaced; returns what was kept.
#[tauri::command]
fn set_favourites(state: State<App>, workspace: String, paths: Vec<String>) -> Result<Vec<String>, String> {
    relay_config::set_favourites(&vault::canon(&workspace_side(&state, &workspace)?.1.vault), &paths)
}
/// The notes of a workspace that point at another through `about:`, `context:` or `with:` (related::linked), for the
/// Pages tree's virtual groups and a project page's auto sections.
#[tauri::command]
async fn notes_linked(app: AppHandle, state: State<'_, App>, folder: String) -> Result<Value, String> {
    let root = vault::canon(&folder);
    if !note_roots(&state)?.contains(&root) { return Err("not a workspace of this Mac".into()); }
    let dir = index_dir(&app);
    tauri::async_runtime::spawn_blocking(move || related::linked(&dir, &root)).await.map_err(|e| e.to_string())?
}
/// Every note of a workspace with its frontmatter values (related::collection), for the collections' table and board.
#[tauri::command]
async fn notes_collection(app: AppHandle, state: State<'_, App>, folder: String) -> Result<Value, String> {
    let root = vault::canon(&folder);
    if !note_roots(&state)?.contains(&root) { return Err("not a workspace of this Mac".into()); }
    let dir = index_dir(&app);
    tauri::async_runtime::spawn_blocking(move || related::collection(&dir, &root)).await.map_err(|e| e.to_string())?
}
/// The saved collection views of a workspace (`.relay/views`): [{name, view}].
#[tauri::command]
fn views_list(state: State<App>, workspace: String) -> Result<Vec<Value>, String> {
    Ok(relay_config::views(&vault::canon(&workspace_side(&state, &workspace)?.1.vault)))
}
/// A view saved under `name`.
#[tauri::command]
fn view_save(state: State<App>, workspace: String, name: String, view: Value) -> Result<(), String> {
    relay_config::save_view(&vault::canon(&workspace_side(&state, &workspace)?.1.vault), &name, &view)
}
#[tauri::command]
fn view_delete(state: State<App>, workspace: String, name: String) -> Result<(), String> {
    relay_config::delete_view(&vault::canon(&workspace_side(&state, &workspace)?.1.vault), &name)
}
/// A note's right rail (related::rail): its backlinks and unlinked mentions with the line around each, and the notes
/// near it. `path` is the note in the workspace `folder`.
#[tauri::command]
async fn note_rail(app: AppHandle, state: State<'_, App>, folder: String, path: String) -> Result<Value, String> {
    let root = vault::canon(&folder);
    if !note_roots(&state)?.contains(&root) { return Err("not a workspace of this Mac".into()); }
    let dir = index_dir(&app);
    tauri::async_runtime::spawn_blocking(move || related::rail(&dir, &root, &path)).await.map_err(|e| e.to_string())?
}
/// The notes Relay's conversations read and wrote in the last `days`, in every workspace: [{key, root, path, at, kind}].
/// Only transcripts written in that window are opened; an agent that keeps no session files is left out.
#[tauri::command]
async fn note_touches(app: AppHandle, state: State<'_, App>, days: u32) -> Result<Value, String> {
    let roots = note_roots(&state)?;
    let main = need_vault(&state)?;
    let since = chrono::Utc::now().timestamp_millis() - days.min(60) as i64 * 86_400_000;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<App>();
        let sids: Vec<(String, agents::Sess)> = state.sids.lock().unwrap().iter().map(|(k, s)| (k.clone(), s.clone())).collect();
        let mut envs: HashMap<&'static str, EnvBuf> = HashMap::new();
        let mut out = vec![];
        for (key, s) in sids {
            let p = agents::get_or_first(Some(&s.provider));
            let eb = envs.entry(p.id()).or_insert_with(|| env_of(&app, &state, p));
            eb.vault = if s.vault.is_empty() { main.clone() } else { s.vault };
            if !written_since(p, &eb.env(), &s.sid, since) { continue; }
            out.extend(touches::in_roots(p.session_touches(&eb.env(), &s.sid, since), &roots).iter().map(|t| touches::touch_json(&key, t)));
        }
        Value::from(out)
    }).await.map_err(|e| e.to_string())
}

/// The Google account gcloud is signed in with, the settings window shows it.
#[tauri::command]
async fn gcloud_status(state: State<'_, App>) -> Result<String, String> {
    let path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || gcloud::account(&path)).await.map_err(|e| e.to_string())?
}

/// The GitHub login gh is signed in with, the settings window shows it.
#[tauri::command]
async fn github_status(state: State<'_, App>) -> Result<String, String> {
    Ok(gh(&state, &["api", "user", "--jq", ".login"])?.trim().to_string())
}

const PR_FIELDS: &str = "... on PullRequest{number title url isDraft createdAt updatedAt headRefName repository{nameWithOwner} author{login} reviewDecision commits(last:1){nodes{commit{statusCheckRollup{state}}}}}";

/// Open pull requests: the ones the user wrote and the ones waiting on their review, within the owners
/// from the settings (empty: everywhere), each with the vault project of its repo.
#[tauri::command]
async fn github_prs(state: State<'_, App>) -> Result<Value, String> {
    let (owners, v) = { let s = state.settings.lock().unwrap(); (s["github"]["owners"].as_str().unwrap_or("").to_string(), s["vault"].as_str().unwrap_or("").to_string()) };
    let scope: String = owners.split([' ', ',']).filter(|o| !o.is_empty()).map(|o| format!(" user:{o}")).collect();
    let q = |who: &str| format!("is:pr is:open archived:false sort:updated-desc {who}{scope}");
    // ponytail: one page of 50 per list, paging once there are more open PRs than that
    let query = format!("query($a:String!,$r:String!){{mine:search(query:$a,type:ISSUE,first:50){{nodes{{{PR_FIELDS}}}}} review:search(query:$r,type:ISSUE,first:50){{nodes{{{PR_FIELDS}}}}}}}");
    let out = gh(&state, &["api", "graphql", "-f", &format!("query={query}"), "-f", &format!("a={}", q("author:@me")), "-f", &format!("r={}", q("review-requested:@me"))])?;
    let data: Value = serde_json::from_str(&out).map_err(|e| format!("gh: {e}"))?;
    let map = repo_projects(&v);
    let rows = |k: &str| -> Vec<Value> {
        data["data"][k]["nodes"].as_array().into_iter().flatten().filter(|n| n["number"].is_number()).map(|n| {
            let repo = n["repository"]["nameWithOwner"].as_str().unwrap_or("");
            json!({"number": n["number"], "title": n["title"], "url": n["url"], "repo": repo, "draft": n["isDraft"], "created": n["createdAt"],
                "updated": n["updatedAt"], "branch": n["headRefName"], "author": n["author"]["login"], "review": n["reviewDecision"],
                "ci": n["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"], "project": map.get(&repo.to_lowercase())})
        }).collect()
    };
    Ok(json!({"mine": rows("mine"), "review": rows("review")}))
}

const PR_DETAIL: &str = "query($o:String!,$n:String!,$p:Int!){repository(owner:$o,name:$n){pullRequest(number:$p){ number title url body state isDraft createdAt author{login} baseRefName headRefName headRefOid additions deletions changedFiles mergeable reviewDecision reviewRequests(first:10){nodes{requestedReviewer{... on User{login} ... on Team{name}}}} commits(last:1){nodes{commit{statusCheckRollup{state contexts(first:50){nodes{... on CheckRun{name conclusion status detailsUrl} ... on StatusContext{context state targetUrl}}}}}}} comments(last:50){nodes{author{login} body createdAt url}} reviews(last:30){nodes{author{login} state body createdAt}} reviewThreads(last:30){nodes{path line isResolved isOutdated comments(first:10){nodes{author{login} body createdAt}}}} files(first:100){nodes{path additions deletions}} }}}";

/// One pull request in full for the side panel: description, checks, conversation, inline threads, files.
// ponytail: the last 50 comments, 30 reviews and 30 threads, one page each, enough for a PR you read in a side panel
#[tauri::command]
async fn github_pr(state: State<'_, App>, repo: String, number: u32) -> Result<Value, String> {
    let ok = |s: &str| !s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let (owner, name) = repo.split_once('/').filter(|(o, n)| ok(o) && ok(n)).ok_or_else(|| trc("err.bad_repo"))?;
    let out = gh(&state, &["api", "graphql", "-f", &format!("query={PR_DETAIL}"), "-f", &format!("o={owner}"), "-f", &format!("n={name}"), "-F", &format!("p={number}")])?;
    let v: Value = serde_json::from_str(&out).map_err(|e| format!("gh: {e}"))?;
    let pr = &v["data"]["repository"]["pullRequest"];
    if pr.is_null() { return Err(trc("err.no_pr")); }
    Ok(pr.clone())
}

/// `owner/repo` split and checked: letters, digits, - _ . only.
fn repo_parts(repo: &str) -> Result<(String, String), String> {
    let ok = |s: &str| !s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    repo.split_once('/').filter(|(o, n)| ok(o) && ok(n)).map(|(o, n)| (o.to_string(), n.to_string())).ok_or_else(|| trc("err.bad_repo"))
}

/// The files a PR changes with their patch (unified diff hunks), for the review screen.
// ponytail: one page of 100 files, a PR bigger than that shows its first 100
#[tauri::command]
async fn github_pr_files(state: State<'_, App>, repo: String, number: u32) -> Result<Value, String> {
    let (owner, name) = repo_parts(&repo)?;
    let out = gh(&state, &["api", &format!("repos/{owner}/{name}/pulls/{number}/files?per_page=100")])?;
    let v: Value = serde_json::from_str(&out).map_err(|e| format!("gh: {e}"))?;
    Ok(json!(v.as_array().into_iter().flatten().map(|f| json!({
        "path": f["filename"], "status": f["status"], "additions": f["additions"], "deletions": f["deletions"], "patch": f["patch"],
    })).collect::<Vec<_>>()))
}

/// The merge method a repo allows, as GitHub's repo answer says: squash when it is allowed, else a merge commit, else
/// a rebase (a repo that allows one gets that one).
fn merge_flag(repo: &Value) -> Result<&'static str, String> {
    let on = |k: &str| repo[k].as_bool().unwrap_or(false);
    if on("allow_squash_merge") { Ok("--squash") } else if on("allow_merge_commit") { Ok("--merge") } else if on("allow_rebase_merge") { Ok("--rebase") } else { Err("the repo allows no merge method".into()) }
}

/// A commit the webview names must be a whole hash.
fn commit_ok(head: &Option<String>) -> Result<(), String> {
    if head.as_ref().is_some_and(|h| h.len() != 40 || !h.bytes().all(|b| b.is_ascii_hexdigit())) { return Err("not a commit".into()); }
    Ok(())
}

/// Merge a PR with gh and the repo's own merge method: only from a phone's confirmed tap (share.rs `work`, after the
/// runner checked that the PR is a pipeline's, with green checks) or an agent's `relay pr.merge` the user said yes to.
/// `head`: the commit they saw, GitHub refuses when the PR is at another by then. gh refuses what the repo's rules refuse.
#[tauri::command]
async fn github_pr_merge(state: State<'_, App>, repo: String, number: u32, head: Option<String>) -> Result<(), String> {
    commit_ok(&head)?;
    let (owner, name) = repo_parts(&repo)?;
    let slug = format!("{owner}/{name}");
    let v: Value = serde_json::from_str(&gh(&state, &["api", &format!("repos/{slug}")])?).map_err(|e| format!("gh: {e}"))?;
    let number = number.to_string();
    let mut args = vec!["pr", "merge", &number, "-R", &slug, merge_flag(&v)?];
    if let Some(h) = &head { args.extend(["--match-head-commit", h]); }
    gh(&state, &args).map(|_| ())
}

/// Post a review on a PR: the verdict, the summary and the line comments. Only after the user
/// confirmed it: in the review screen's dialog, or on the card of an agent's `relay pr.review`.
/// `head`: the commit they read, the review is posted on that one (without it GitHub takes the newest).
#[tauri::command]
async fn github_pr_review(state: State<'_, App>, repo: String, number: u32, event: String, body: String, comments: Vec<Value>, head: Option<String>) -> Result<(), String> {
    commit_ok(&head)?;
    let (owner, name) = repo_parts(&repo)?;
    if !["APPROVE", "REQUEST_CHANGES", "COMMENT"].contains(&event.as_str()) { return Err(format!("unknown review event {event}")); }
    if body.len() > 65_000 || comments.len() > 100 { return Err("review too large".into()); }
    let comments = comments.iter().map(|c| {
        let path = c["path"].as_str().filter(|p| !p.is_empty() && p.len() <= 1000).ok_or("comment path")?;
        let line = c["line"].as_u64().filter(|l| *l > 0).ok_or("comment line")?;
        let side = c["side"].as_str().filter(|s| ["LEFT", "RIGHT"].contains(s)).unwrap_or("RIGHT");
        let text = c["body"].as_str().filter(|b| !b.trim().is_empty() && b.len() <= 65_000).ok_or("comment text")?;
        Ok(json!({ "path": path, "line": line, "side": side, "body": text }))
    }).collect::<Result<Vec<_>, &str>>()?;
    let mut input = json!({ "event": event, "body": body, "comments": comments });
    if let Some(h) = head { input["commit_id"] = h.into(); }
    let input = input.to_string();
    let bin = in_path(&state, "gh").ok_or_else(|| trc("err.no_gh"))?;
    let mut child = Command::new(bin).args(["api", "-X", "POST", &format!("repos/{owner}/{name}/pulls/{number}/reviews"), "--input", "-"])
        .env("PATH", &state.path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    child.stdin.take().ok_or("gh stdin")?.write_all(input.as_bytes()).map_err(|e| e.to_string())?;
    let o = child.wait_with_output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err(format!("gh: {}", String::from_utf8_lossy(&o.stderr).trim())) }
}

// ---------- Mail: IMAP (Gmail or any server) in mail/, the app password stays in the macOS keychain.
// Listing and reading never change a flag (EXAMINE and BODY.PEEK). The writes are read/unread and, with the
// experimental flag on, archive/trash, all on the user's click. Nothing here sends: a reply only becomes a draft.

/// A configured account by email, "" for the one the sidebar shows (chosen in the settings, else the first).
fn mail_acct(state: &App, want: &str) -> Result<mail::Account, String> {
    let s = state.settings.lock().unwrap();
    let want = if want.is_empty() { s["mail"]["account"].as_str().unwrap_or("") } else { want };
    mail::pick_account(&mail::accounts(&s["mail"]), want).ok_or_else(|| trc("err.no_mail_account"))
}

/// One page of 50 mails from one account's inbox, page 1 is the newest. The window merges the accounts.
#[tauri::command]
async fn mail_list(state: State<'_, App>, account: String, page: u32) -> Result<Value, String> {
    let a = mail_acct(&state, &account)?;
    state.mail.list(&a, page.clamp(1, 1000), mail_experimental(&state)).await
}

/// One mail for the panel: its text, the sanitized HTML as a srcdoc document (or null), the attachments.
#[tauri::command]
async fn mail_read(state: State<'_, App>, account: String, id: String) -> Result<Value, String> {
    let a = mail_acct(&state, &account)?;
    state.mail.open(&a, &id).await
}

/// Today's mail detail: a mail's whole thread, its reply headers (`read` with `headers`), or a draft saved in Drafts.
/// Nothing is ever sent. The same checks as the agent's relay-mail tools.
#[tauri::command]
async fn mail_tool(state: State<'_, App>, name: String, args: Value) -> Result<Value, String> {
    if !["thread", "read", "save_draft", "attachment"].contains(&name.as_str()) { return Err(format!("Unknown mail tool {name}")); }
    let (on, accts, default) = { let s = state.settings.lock().unwrap(); (s["mail"]["on"] == true, mail::accounts(&s["mail"]), s["mail"]["account"].as_str().unwrap_or("").to_string()) };
    if !on { return Err("Mail is switched off in the app.".into()); }
    let dl = PathBuf::from(home()).join("Downloads/Relay-mail");
    state.mail.run(&accts, &default, &name, &args, &dl).await
}

/// Mark one mail read or unread, on the user's click.
#[tauri::command]
async fn mail_seen(state: State<'_, App>, account: String, id: String, seen: bool) -> Result<(), String> {
    let a = mail_acct(&state, &account)?;
    state.mail.set_seen(&a, &id, seen).await
}

fn mail_experimental(state: &App) -> bool { state.settings.lock().unwrap()["mail"]["experimental"] == true }

/// Archive (`trash` false) or move to Trash, the mails the user picked. Only with the experimental mail flag on.
#[tauri::command]
async fn mail_move(state: State<'_, App>, account: String, ids: Vec<String>, trash: bool) -> Result<(), String> {
    if !mail_experimental(&state) { return Err("Archive and delete are experimental, switch them on in Settings › Mail".into()); }
    let a = mail_acct(&state, &account)?;
    state.mail.move_to(&a, &ids, trash).await
}

/// Settings › Mail the guided way: the app password goes straight into the keychain (service relay-mail, account
/// the email, over stdin so it never shows in the process list), then a login test. A password the server refuses
/// is removed again, the one saved before it put back. No host is Gmail (app password), else any IMAP server. Returns the account for the settings,
/// the window adds and saves it.
#[tauri::command]
async fn mail_connect(state: State<'_, App>, email: String, password: String, host: Option<String>, port: Option<u16>) -> Result<Value, String> {
    let email = email.trim().to_string();
    let host = host.map(|h| h.trim().to_string()).unwrap_or_default();
    let mut account = json!({"email": email, "keychain_service": "relay-mail", "keychain_account": email});
    if !host.is_empty() { account["host"] = json!(host); account["port"] = json!(port.unwrap_or(993)); }
    let a = mail::accounts(&json!({"accounts": [account.clone()]})).pop().ok_or_else(|| trc("err.mail_account"))?;
    let pw = if host.is_empty() {
        let pw: String = password.chars().filter(|c| !c.is_whitespace()).collect(); // Google shows it in groups of four
        if !(8..=64).contains(&pw.len()) || !pw.chars().all(|c| c.is_ascii_alphanumeric()) { return Err(trc("err.mail_pw")); }
        pw
    } else {
        if !(1..=256).contains(&password.chars().count()) || password.chars().any(char::is_control) { return Err(trc("err.mail_pw_any")); }
        password
    };
    let before = secrets::get("relay-mail", &email);
    secrets::set("relay-mail", &email, &pw)?;
    match state.mail.test(&a).await {
        Ok(n) => Ok(json!({"account": account, "result": n})),
        Err(e) => {
            // a typo while connecting again: the password that worked comes back
            if e.starts_with("Login failed") { match before { Some(old) => secrets::set("relay-mail", &email, &old), None => secrets::delete("relay-mail", &email) }.ok(); }
            Err(e)
        }
    }
}

/// Try an account from the settings window, saved or not yet: log in and count the inbox.
#[tauri::command]
async fn mail_test(state: State<'_, App>, account: Value) -> Result<String, String> {
    let a = mail::accounts(&json!({"accounts": [account]})).pop().ok_or_else(|| trc("err.mail_account"))?;
    state.mail.test(&a).await
}

/// Disconnect Mail with "also delete the passwords": the ones this app put in the keychain (service relay-mail, one per
/// account). A password an account brought along (himalaya's) is not ours and stays.
#[tauri::command]
fn mail_forget(emails: Vec<String>) -> Result<(), String> {
    emails.iter().try_for_each(|email| secrets::delete("relay-mail", email))
}

/// Settings › Calendar: save a calendar's secret iCal address in the keychain and try it (calendar::connect).
#[tauri::command]
async fn calendar_connect(email: String, url: String) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || calendar::connect(&email, &url)).await.map_err(|e| e.to_string())?
}

/// The meetings of the next hours, for Waiting: { meetings, errors }.
#[tauri::command]
async fn calendar_meetings(state: State<'_, App>) -> Result<Value, String> {
    let s = state.settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || calendar::upcoming(&s)).await.map_err(|e| e.to_string())
}

/// The meetings of `days` days from `from` (YYYY-MM-DD, at most 14): { meetings, errors }. The phone's Today shows
/// yesterday to three days ahead, which `calendar_meetings` (today and the next hours) does not hold.
#[tauri::command]
async fn calendar_days(state: State<'_, App>, from: String, days: u32) -> Result<Value, String> {
    let s = state.settings.lock().unwrap().clone();
    let first = chrono::NaiveDate::parse_from_str(&from, "%Y-%m-%d").map_err(|_| "date is YYYY-MM-DD")?;
    tauri::async_runtime::spawn_blocking(move || calendar::range(&s, first, days.min(14))).await.map_err(|e| e.to_string())?
}

// ---------- Work machines (machines.rs, packages/relay-server): pairing, status, the mirror.

/// Save settings changed here (not by the settings window), and tell both windows.
fn save_settings(app: &AppHandle, s: &Value) -> Result<(), String> {
    // atomic: a crash mid-write leaves the old settings, never half a file
    relay_remote::sync::write_atomic(&data_dir(app).join("settings.json"), serde_json::to_string_pretty(s).unwrap().as_bytes(), None).map_err(|e| e.to_string())?;
    app.emit("settings-changed", s).ok();
    Ok(())
}
/// Pair with the line `relay-server pair` printed. The machine is saved under the name given, else its host name.
/// `shared_only`: for shared vaults only, saved with the machine in the same write, so no mirror round ever sees it
/// without the flag. Pairing it again the other way is refused: Forget first, so the flag never goes off silently.
#[tauri::command]
async fn machine_pair(app: AppHandle, state: State<'_, App>, line: String, name: String, shared_only: Option<bool>) -> Result<Value, String> {
    let shared_only = shared_only.unwrap_or(false);
    let fp = relay_remote::proto::PairLine::parse(&line).map(|l| l.fp).unwrap_or_default();
    // one this Mac keeps as a vault admin (shared_vaults::keepers) has no mirror to lose: pairing replaces it
    let other_way = |s: &Value| s["machines"].as_array().into_iter().flatten().any(|x| x["fp"] == fp.as_str() && x["auto"] != true && machines::shared_only(x) != shared_only);
    if other_way(&state.settings.lock().unwrap()) { return Err(trc("err.machine_repair")); }
    let (id, me) = (state.machines.id.clone(), sys_name());
    let (l, info) = tauri::async_runtime::spawn_blocking(move || relay_remote::client::pair(&line, &id, &me)).await.map_err(|e| e.to_string())??;
    let name: String = if name.trim().is_empty() { info.host.clone() } else { name.trim().chars().take(60).collect() };
    let mut m = json!({"id": &l.fp[..12], "name": name, "host": l.host, "port": l.port, "fp": l.fp});
    if shared_only { m["sharedOnly"] = json!(true); }
    let mut s = state.settings.lock().unwrap();
    if other_way(&s) { return Err(trc("err.machine_repair")); }
    let list = s["machines"].as_array_mut().unwrap();
    list.retain(|x| x["fp"] != m["fp"]);
    list.push(m.clone());
    save_settings(&app, &s)?;
    Ok(m)
}
/// A one-time pairing for a phone of this Mac on a machine: the line (with the machine's address as this Mac knows it,
/// and the key to this Mac's mirror there, so the phone can open it while this Mac is closed) and the same as a QR code
/// (SVG). The phone then sees this Mac's conversations there; it works once, for 10 minutes.
#[tauri::command]
async fn machine_pair_phone(app: AppHandle, state: State<'_, App>, id: String) -> Result<Value, String> {
    let m = machines::Machines::find(&state.settings.lock().unwrap(), &id).ok_or_else(|| trc("err.no_machine"))?;
    // the phone gets the mirror's key and starts conversations there: neither exists on one for shared vaults only
    if machines::shared_only(&m) { return Err(trc("err.machine_shared_only")); }
    let c = state.machines.client(&m);
    let key = mirror::key(&data_dir(&app), &id)?;
    let code = tauri::async_runtime::spawn_blocking(move || c.pair_device()).await.map_err(|e| e.to_string())??;
    // the phone's proof of its signing key for /share-phone (share.rs): from here to the phone, never to the machine
    let link = relay_remote::tls::random_key();
    share::add_link(&app, &id, &link);
    let s = |k: &str| m[k].as_str().unwrap_or("").to_string();
    // every address of the machine, so the phone pairs from whichever network it is on
    let hosts = machines::hosts(&m);
    let line = relay_remote::proto::PairLine { host: hosts.first().cloned().unwrap_or_default(), alts: hosts.into_iter().skip(1).collect(), port: m["port"].as_u64().unwrap_or(0) as u16, fp: s("fp"), code, key: Some(key.clone()), link: Some(link), ..Default::default() }.format();
    let qr = qrcode::QrCode::new(&line).map_err(|e| e.to_string())?.render::<qrcode::render::svg::Color>().min_dimensions(240, 240).build();
    Ok(json!({"line": line, "qr": qr, "ntfy": ntfy_url(&key)}))
}
/// How this Mac starts Claude on a machine, for a conversation its phone starts there: Claude's settings here without
/// the mail tools (answered by this app) or this Mac's accounts (the machine has its own login), and the mirror's flags
/// for the vault there, as `spawn` (session/mod.rs) adds them. `agents`: the others' settings (`agent_profile`), by id.
fn machine_profile(mut opts: Value, mut grants: agent_core::Grants, agents: Value, info: &relay_remote::proto::Info, notify: &str, switch: relay_remote::proto::Switch) -> Value {
    grants.mail = false;
    if let Some(o) = opts.as_object_mut() { for k in ["account", "accounts", "active"] { o.remove(k); } }
    // ponytail: the grants also go in `opts` under their old keys, for a relay-server from before `grants` (it reads
    // the fence from there); drop once every server runs a version that reads `grants`
    if opts.is_null() { opts = json!({}); }
    if let (Some(o), Value::Object(g)) = (opts.as_object_mut(), json!(grants)) { o.extend(g); }
    let (args, env) = mirror::session_args(info, &format!("{}/vault", info.work));
    // for a conversation the phone starts there: whether the server may move it to another login at a usage limit
    json!({"opts": opts, "grants": grants, "args": args, "env": env, "notify": notify, "switch": switch, "agents": agents})
}
/// An agent's part of the profile: its settings here without this Mac's accounts, and what the phone picks from.
fn agent_profile(p: &dyn AgentProvider, mut opts: Value, mut grants: agent_core::Grants, switch: relay_remote::proto::Switch) -> Value {
    grants.mail = false;
    if let Some(o) = opts.as_object_mut() { for k in ["account", "accounts", "active"] { o.remove(k); } }
    json!({"opts": opts, "grants": grants, "models": p.models(), "efforts": p.efforts(), "switch": switch})
}
fn ntfy_url(mirror_key: &str) -> String { relay_remote::sync::ntfy_url(mirror_key) }
/// This Mac's name, for the server's list of paired devices.
pub(crate) fn sys_name() -> String {
    Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|n| !n.is_empty()).unwrap_or_else(|| "Relay".into())
}
/// Whether a machine answers, with what it says about itself.
#[tauri::command]
async fn machine_status(state: State<'_, App>, id: String) -> Result<Value, String> {
    let m = machines::Machines::find(&state.settings.lock().unwrap(), &id).ok_or_else(|| trc("err.no_machine"))?;
    let c = state.machines.client(&m);
    let r = tauri::async_runtime::spawn_blocking(move || c.info_any()).await.map_err(|e| e.to_string())?;
    let proto = relay_remote::proto::PROTO;
    Ok(match r {
        Ok(i) if i.proto == proto => json!({"ok": true, "host": i.host, "via": machines::via(&m), "version": i.version, "os": i.os, "update": i.update, "appUpdate": i.app_update, "repos": !i.repos.is_empty(), "claude": i.claude_version, "agents": i.agents}),
        // it answers but speaks another protocol: the page says which side to update, with the commands
        Ok(i) => json!({"ok": false, "outdated": if i.proto < proto { "server" } else { "app" }, "version": i.version, "os": i.os, "update": i.update, "appUpdate": i.app_update,
            "error": format!("relay-server {} speaks protocol {}, this Relay {proto}", i.version, i.proto)}),
        Err(e) => json!({"ok": false, "error": e}),
    })
}
/// Update a machine's relay-server to this Relay's version from here: the server fetches this version's official
/// release itself and goes on in it; this waits until it answers with the new version ({version}). Relay on a Mac
/// updates to the newest release, and only with `force` while conversations work there ({busy}, how many).
#[tauri::command]
async fn machine_update(state: State<'_, App>, id: String, force: bool) -> Result<Value, String> {
    let m = machines::Machines::find(&state.settings.lock().unwrap(), &id).ok_or_else(|| trc("err.no_machine"))?;
    let c = state.machines.client(&m);
    update_server(c, force).await
}
/// An organisation's server (team server `fp`) brought to this Relay's version, as `machine_update` does a machine:
/// the server takes it from an organisation admin only, an official signed release only.
#[tauri::command]
async fn team_server_update(state: State<'_, App>, fp: String) -> Result<Value, String> {
    let c = team::client_for(&state, &fp)?;
    update_server(c, false).await
}
/// What an organisation admin's Relay knows of the organisation's server (team server `fp`): its relay-server version
/// and whether it takes an update from here. A member gets the server's refusal.
#[tauri::command]
async fn team_server_info(state: State<'_, App>, fp: String) -> Result<Value, String> {
    let c = team::client_for(&state, &fp)?;
    tauri::async_runtime::spawn_blocking(move || {
        let i = c.info_any()?;
        Ok(json!({"version": i.version, "update": i.update && i.os == "linux", "claude": i.claude_version, "claudeUpdate": i.update, "agents": i.agents}))
    }).await.map_err(|e| e.to_string())?
}
/// An agent on a machine updated there with its own `update`, or installed: {before, after, output}. Not on Relay on a
/// Mac or the Relay app on Windows as a machine (`update` false there), which update their agents themselves.
#[tauri::command]
async fn machine_agent_update(state: State<'_, App>, id: String, agent: String) -> Result<Value, String> {
    let m = machines::Machines::find(&state.settings.lock().unwrap(), &id).ok_or_else(|| trc("err.no_machine"))?;
    let c = state.machines.client(&m);
    tauri::async_runtime::spawn_blocking(move || c.agent_update(&agent)).await.map_err(|e| e.to_string())?
}
/// An agent's login on a machine (`machine`) or an organisation's server (`team`, its fp), signed in from here: `step`
/// start ({url, code}), code (with `code`), status or cancel (relay-server sign_in.rs).
#[tauri::command]
async fn server_login(state: State<'_, App>, machine: Option<String>, team: Option<String>, agent: String, step: String, code: Option<String>) -> Result<Value, String> {
    if !["start", "code", "status", "cancel"].contains(&step.as_str()) { return Err(format!("no such step {step:?}")); }
    let c = match (machine, team) {
        (Some(id), _) => state.machines.client(&machines::Machines::find(&state.settings.lock().unwrap(), &id).ok_or_else(|| trc("err.no_machine"))?),
        (None, Some(fp)) => team::client_for(&state, &fp)?,
        (None, None) => return Err(trc("err.no_machine")),
    };
    tauri::async_runtime::spawn_blocking(move || c.agent_login(&agent, &step, code.as_deref().unwrap_or(""))).await.map_err(|e| e.to_string())?
}
/// An agent on an organisation's server (team server `fp`) updated there, as `machine_agent_update`: the server
/// takes it from an organisation admin only.
#[tauri::command]
async fn team_server_agent_update(state: State<'_, App>, fp: String, agent: String) -> Result<Value, String> {
    let c = team::client_for(&state, &fp)?;
    tauri::async_runtime::spawn_blocking(move || c.agent_update(&agent)).await.map_err(|e| e.to_string())?
}
/// A relay-server (a machine, an organisation's server) updated to this Relay's version over `c`.
async fn update_server(c: relay_remote::client::Client, force: bool) -> Result<Value, String> {
    use relay_remote::client::Updating;
    if cfg!(debug_assertions) { return Err(trc("err.update_dev")); }
    let version = env!("CARGO_PKG_VERSION");
    tauri::async_runtime::spawn_blocking(move || {
        let info = c.info_any()?;
        if !info.app_update && (!info.update || info.os != "linux") { return Err(trc("err.update_old")); }
        // the server fetches the official release itself (relay-server upgrade.rs install_release), as for the phone;
        // one from before 0.0.95 doesn't know the request (a 0.0.94 one refuses it to a vaults-only device): by hand once
        match c.update_release(version, force) {
            Err(e) if e.contains("unknown request") || e.contains("only shares vaults") => Err(trc("err.update_old")),
            Err(e) => Err(e),
            Ok(Updating::Busy(n)) => Ok(json!({"busy": n})),
            // it restarts after the update
            Ok(Updating::To(v)) => if c.back_with(&v) { Ok(json!({"version": v})) } else { Err(trc("err.update_back")) },
        }
    }).await.map_err(|e| e.to_string())?
}
/// For setting up a machine: this Relay's version, the relay-server image of the same version speaks its protocol.
#[tauri::command]
fn server_setup() -> Value {
    // a development build sits between two releases: no image has its version, the newest one is the closest
    let dev = cfg!(debug_assertions);
    json!({"version": if dev { "latest" } else { env!("CARGO_PKG_VERSION") }, "image": "ghcr.io/relay-inc/relay-server", "dev": dev})
}
/// This Mac as a work machine (host.rs): whether it runs, its RAM disk, the devices paired with it.
#[tauri::command]
async fn host_status() -> Value { tauri::async_runtime::spawn_blocking(host::status).await.unwrap_or_default() }
/// Turn this Mac as a work machine on or off; its status after.
#[tauri::command]
async fn host_set(on: bool) -> Result<Value, String> { tauri::async_runtime::spawn_blocking(move || host::set(on)).await.map_err(|e| e.to_string())? }
/// A one-time line to pair another Mac's Relay with this one's server.
#[tauri::command]
async fn host_pair() -> Result<String, String> { tauri::async_runtime::spawn_blocking(host::pair).await.map_err(|e| e.to_string())? }
/// Forget a machine here. Its conversations there stop (nothing would ever reach them again) and lose their bind; on
/// the machine `relay-server revoke` unpairs this Mac.
#[tauri::command]
async fn machine_forget(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || forget_machine(&app, &app.state::<App>(), &id)).await.map_err(|e| e.to_string())?
}
fn forget_machine(app: &AppHandle, state: &App, id: &str) -> Result<(), String> {
    for k in state.machines.keys_on(id) { session::end(state, &k); }
    orch::unpaired(app, id);
    let m = {
        let mut s = state.settings.lock().unwrap();
        let m = machines::Machines::find(&s, id);
        s["machines"].as_array_mut().unwrap().retain(|m| m["id"] != id);
        machines::Machines::unset(&mut s, id);
        save_settings(app, &s)?;
        m
    };
    // out of the settings first, so no new round starts for it
    state.mirrors.forget(&data_dir(app), id);
    state.machines.forget(id);
    share::forget(app, id);
    // its mirror there goes too, when it still answers
    if let Some(m) = m { state.machines.client(&m).wipe().ok(); }
    Ok(())
}
/// The vault folders that stay on this Mac, out of a machine's mirror, and the minutes between its rounds (0 = all the
/// time). The next round comes at once.
#[tauri::command]
fn set_machine_mirror(app: AppHandle, state: State<App>, id: String, exclude: Vec<String>, every: u64) -> Result<(), String> {
    let exclude: Vec<String> = exclude.into_iter().map(|e| e.trim().trim_matches('/').to_string()).filter(|e| !e.is_empty()).collect();
    if let Some(e) = exclude.iter().find(|e| !relay_remote::sync::safe_rel(e)) { return Err(trc_v("err.machine_folder", e)); }
    let mut s = state.settings.lock().unwrap();
    let m = s["machines"].as_array_mut().unwrap().iter_mut().find(|m| m["id"] == id.as_str()).ok_or_else(|| trc("err.no_machine"))?;
    m["mirror"] = json!({"exclude": exclude, "every": every.min(mirror::EVERY_MAX)});
    state.mirrors.ask(&id);
    save_settings(&app, &s)
}
/// A machine's addresses, in the order they are tried (the first stays `host` for older builds). Every one must pass
/// the rule pairing has; the machine's connections use the new list from the next call.
#[tauri::command]
fn set_machine_hosts(app: AppHandle, state: State<App>, id: String, hosts: Vec<String>) -> Result<(), String> {
    let mut s = state.settings.lock().unwrap();
    let m = s["machines"].as_array_mut().unwrap().iter_mut().find(|m| m["id"] == id.as_str()).ok_or_else(|| trc("err.no_machine"))?;
    let mut next = m.clone();
    next["hosts"] = json!(hosts.iter().map(|h| h.trim()).collect::<Vec<_>>());
    if hosts.is_empty() { return Err(trc("err.machine_host")); }
    machines::normalize(&mut next);
    if !machines::valid(&next) { return Err(trc("err.machine_host")); }
    *m = next;
    save_settings(&app, &s)
}
/// What the mirror of a machine did lately: {at, pushed, pulled, conflicts, skipped, errors, held, locked, in_ram}, or null.
#[tauri::command]
fn mirror_status(state: State<App>, id: String) -> Value { json!(state.mirrors.status.lock().unwrap().get(&id)) }
/// The deletes a machine's mirror holds back go through in its next round.
#[tauri::command]
fn mirror_allow_deletes(state: State<App>, id: String, paths: Vec<String>) { state.mirrors.allow_deletes(&id, paths) }
/// Or they are undone: the next round copies those files back where they were deleted.
#[tauri::command]
fn mirror_restore_held(app: AppHandle, state: State<App>, id: String) { state.mirrors.restore_held(&data_dir(&app), &id) }
/// Where the running round of a machine's mirror is, null between rounds.
#[tauri::command]
fn mirror_progress(state: State<App>, id: String) -> Value { json!(state.mirrors.progress.lock().unwrap().get(&id)) }
/// The machines for the composer's pick, from the poller (no network): [{id, name, online, default}], `default` the one
/// a conversation runs on without a pick.
#[tauri::command]
fn machines_list(state: State<App>) -> Value { state.machines.status_list(&state.settings.lock().unwrap()) }
/// Where new conversations run when nothing is picked: "" this Mac, or a machine's id (Settings › Machines).
#[tauri::command]
fn set_machines_default(app: AppHandle, state: State<App>, id: String) -> Result<(), String> {
    let mut s = state.settings.lock().unwrap();
    let m = if id.is_empty() { None } else { Some(machines::Machines::find(&s, &id).ok_or_else(|| trc("err.no_machine"))?) };
    if m.is_some_and(|m| machines::shared_only(&m)) { return Err(trc("err.machine_shared_only")); }
    s["machines_default"] = json!(id);
    save_settings(&app, &s)
}
/// Conversation key -> machine name and folder, for the conversations that run on one.
#[tauri::command]
fn chat_machines(state: State<App>) -> Value { state.machines.chat_machines(&state.settings.lock().unwrap()) }

/// Native folder picker (blocking, so async keeps it off the main thread). None when cancelled.
#[tauri::command]
async fn pick_folder(app: AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    app.dialog().file().blocking_pick_folder().and_then(|p| p.into_path().ok()).map(|p| p.to_string_lossy().into_owned())
}

/// Native picker for one mapped path, a file or a folder, opening in `start` (the vault); a file only of `extensions` when given.
#[tauri::command]
async fn pick_path(app: AppHandle, folder: bool, start: Option<String>, extensions: Option<Vec<String>>) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut d = app.dialog().file();
    if let Some(e) = &extensions { d = d.add_filter("Audio", &e.iter().map(String::as_str).collect::<Vec<_>>()); }
    if let Some(s) = start.filter(|s| !s.is_empty()) { d = d.set_directory(s); }
    let p = if folder { d.blocking_pick_folder() } else { d.blocking_pick_file() };
    p.and_then(|p| p.into_path().ok()).map(|p| p.to_string_lossy().into_owned())
}

/// Mark a reminder done, push it to a new date (ISO, tomorrow, +1w, monday...), or drop it.
#[tauri::command]
fn reminder(app: AppHandle, action: String, id: String, date: Option<String>) -> Result<String, String> {
    if !["done", "push", "drop"].contains(&action.as_str()) { return Err("unknown action".into()); }
    if id.len() != 8 || !id.chars().all(|c| c.is_ascii_hexdigit()) { return Err("bad id".into()); }
    let (file, log, lang) = rem_ctx(&app)?;
    let r = reminders::act(&file, &log, &action, &id, date.as_deref(), chrono::Local::now().date_naive());
    tray::refresh(&app);
    r.map_err(|e| rem_err(lang, e))
}

/// A new reminder, the file created when the vault has none yet. Returns its id.
#[tauri::command]
fn reminder_add(app: AppHandle, text: String, date: String, project: Option<String>, repeat: Option<String>) -> Result<String, String> {
    let (file, log, lang) = rem_ctx(&app)?;
    let r = reminders::add(&file, &log, &text, &date, project.as_deref(), repeat.as_deref(), chrono::Local::now().date_naive());
    tray::refresh(&app);
    r.map_err(|e| rem_err(lang, e))
}

/// The settings window, on `tab` when given (Relay › Check for Updates opens "updates"): an open window is told
/// with "settings-go", a new one starts on it (window.__relayTab, read by src/application/settings/window.ts).
fn open_settings(app: &AppHandle, tab: Option<&str>) {
    // a page, or "servers:<route>" (a place on Organisations and servers: hex ids, `org:<fp>#<tab>@<workspace>`)
    let tab = tab.filter(|t| t.len() <= 200 && t.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-:#@".contains(c)));
    if let Some(w) = app.get_webview_window("settings") {
        if let Some(t) = tab { app.emit_to("settings", "settings-go", t).ok(); }
        w.set_focus().ok(); return;
    }
    let title = tr(ui_lang_of(&app.state::<App>().settings.lock().unwrap()), "settings.title");
    tauri::WebviewWindowBuilder::new(app, "settings", tauri::WebviewUrl::App("settings.html".into()))
        .initialization_script(format!("window.__relayTab = {};", json!(tab)))
        .title(title).inner_size(1280.0, 800.0).min_inner_size(720.0, 480.0)
        .minimizable(false).maximizable(false).build().ok();
}
/// The settings button at the bottom of the sidebar: the same window as Relay › Settings…, on Updates when the
/// button shows an update.
#[tauri::command]
fn open_settings_window(app: AppHandle, tab: Option<String>) { open_settings(&app, tab.as_deref()); }

/// The app's own pages: the bundle, IPC, the about: documents a srcdoc frame starts as, and in a dev build the
/// vite server. Any other localhost port is a local service a mail link must not reach without asking.
fn nav_internal(url: &tauri::Url) -> bool {
    matches!(url.scheme(), "tauri" | "ipc" | "about")
        // a plugin's view and an Artifact's local page load in their sandboxed frames from the schemes plugins.rs and
        // artifact.rs serve (without this the navigation is dropped and the frame stays an empty page)
        || (matches!(url.scheme(), "relay-plugin" | "relay-artifact") && url.host_str() == Some("localhost"))
        // Windows: the app's own page has this address there, a reload passes here. WebView2 does not ask for a frame
        || (cfg!(windows) && url.origin().ascii_serialization() == "http://tauri.localhost")
        || (cfg!(debug_assertions) && url.scheme() == "http" && url.host_str() == Some("localhost") && url.port() == Some(1420))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// `relay --cli …`, see actions.rs.
pub fn cli(args: &[String]) -> i32 { actions::cli(args) }

pub fn run() {
    let builder = tauri::Builder::default();
    // a `--screenshot` run starts behind what the person is doing: the app is not brought forward
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(screenshot::target().is_none());
    // Windows: a second start, or a relay:// link (the deep-link feature hands it to on_open_url below), brings the
    // running window up instead of a second Relay. macOS does both itself. Must be the first plugin
    #[cfg(windows)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| { windows::show_active(app); }))
        .plugin(tauri_plugin_notification::init());
    builder
        // settings live in their own small window, the Mac way: open it, or bring it forward when it is open
        .on_menu_event(|app, event| {
            let settings = app.get_webview_window("settings");
            if event.id() == "close-chat" && settings.as_ref().is_some_and(|w| w.is_focused().unwrap_or(false)) {
                settings.unwrap().close().ok(); return;
            }
            if tray::owns(event.id().as_ref()) { return; } // handled by the tray's own listener
            if event.id() == "check-updates" { open_settings(app, Some("updates")); return; }
            if event.id() == "new-window" { windows::open_new(app).map_err(|e| eprintln!("new window: {e}")).ok(); return; }
            // the window the user works in (the webview listens on its own window, backend.ts)
            if event.id() != "settings" { app.emit_to(windows::active(), "menu", event.id().as_ref()).ok(); return; }
            open_settings(app, None);
        })
        // a link clicked inside a mail navigates its sandboxed frame (no scripts run there). Every navigation passes
        // here: the app's own pages load, a web or mailto link goes to the UI to ask first, anything else is dropped
        .plugin(tauri::plugin::Builder::<tauri::Wry>::new("links").on_navigation(|w, url| {
            if nav_internal(url) { return true; }
            // the live webview is claude.ai itself
            if design::is_design(w.label()) {
                if design::host_ok(url) { return true; }
                // a frame inside claude.ai (a check, an embed) would otherwise ask "open this link?" in the main window
                eprintln!("live webview: blocked {url}");
                return false;
            }
            // the viewer is a plain browser window (open_viewer): the picture, the tracker's login and its sign-in
            // pages all load in it, instead of asking "open this link?" in the main window and staying white
            if w.label() == "viewer" && url.scheme() == "https" { return true; }
            if matches!(url.scheme(), "http" | "https" | "mailto") { w.emit("mail-link", url.as_str()).ok(); }
            false
        }).build())
        // the HTML of a plugin's view, with the policy it declares (plugins.rs)
        .register_uri_scheme_protocol("relay-plugin", |ctx, req| plugins::serve(ctx.app_handle(), req.uri().path()))
        // a workspace's files for the webview (images, audio in a page's embeds), nothing outside a workspace (attach.rs)
        // a page Claude Code published as an Artifact, for the Artifact drawer's local preview (artifact.rs)
        .register_uri_scheme_protocol("relay-artifact", |_, req| artifact::serve(req.uri().path(), req.uri().query()))
        .register_uri_scheme_protocol("relay-file", |ctx, req| {
            let state = ctx.app_handle().state::<App>();
            let roots = page_roots(&state).unwrap_or_default();
            attach::serve(&roots, req.uri().path(), req.headers().get("range").and_then(|r| r.to_str().ok()))
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        // relay:// links from Raycast or a browser: the UI handles them (src/app/deep-links.ts), the window comes forward here
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_window_state::Builder::default()
            .with_state_flags(tauri_plugin_window_state::StateFlags::SIZE | tauri_plugin_window_state::StateFlags::POSITION | tauri_plugin_window_state::StateFlags::MAXIMIZED)
            .build())
        // closing the main window hides it: the app keeps running for the menu bar icon, Cmd-Q quits. A window Cmd-N
        // opened closes for good
        .on_window_event(|w, e| {
            windows::track(w, e);
            if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                if w.label() == "main" || w.label() == "capture" { api.prevent_close(); w.hide().ok(); }
            }
        })
        .setup(|app| {
            // a damaged one is moved aside, or the first save would write over it, and the user is told below
            let mut lost: Vec<String> = vec![];
            fn state_file<T: serde::de::DeserializeOwned + Default>(app: &AppHandle, name: &str, lost: &mut Vec<String>) -> T {
                let (v, aside) = relay_remote::sync::load_state(&data_dir(app).join(name));
                lost.extend(aside);
                v
            }
            let _: serde_json::Map<String, Value> = state_file(app.handle(), "ui-state.json", &mut lost); // before a window reads it (ui_state_get)
            windows::open_main(app.handle(), screenshot::target().is_some())?;
            let sids = agents::load_sessions(state_file(app.handle(), "sessions.json", &mut lost));
            let settings = norm(state_file(app.handle(), "settings.json", &mut lost));
            set_cur_lang(ui_lang_of(&settings));
            changes::AUTO_KEEP.store(settings["autoKeepChanges"] == true, std::sync::atomic::Ordering::Relaxed);
            if cfg!(target_os = "macos") { app.set_menu(build_menu(app.handle(), ui_lang_of(&settings), Some(&settings["shortcuts"]))?)?; }
            let pins = state_file(app.handle(), "pins.json", &mut lost);
            let worktrees = state_file(app.handle(), "worktrees.json", &mut lost);
            let machines = machines::Machines::new(&data_dir(app.handle()), state_file(app.handle(), machines::BINDS, &mut lost))?;
            if !lost.is_empty() && screenshot::target().is_none() {
                use tauri_plugin_dialog::DialogExt;
                app.dialog().message(tr_v(ui_lang_of(&settings), "err.damaged", &lost.join(", "))).kind(tauri_plugin_dialog::MessageDialogKind::Warning).show(|_| {});
            }
            app.manage(App { starts: Default::default(), procs: Mutex::new(HashMap::new()), sids: Mutex::new(sids), worktrees: Mutex::new(worktrees), path: login_path(&data_dir(app.handle()).join("login-path")), settings: Mutex::new(settings), limits: Default::default(), asked: Default::default(), spent: Default::default(), mail: mail::Mail::new(), machines, mirrors: Default::default(), orch: Mutex::new(()), proj_vault: Default::default(), extra: Mutex::new(json!([])), shared: Default::default(), tidied: Default::default(), vault_gate: Mutex::new(()), pins: Mutex::new(pins) });
            app.manage(pty::Ptys::default());
            app.manage(plugins::Plugins::default());
            app.manage(dictation::Dictation::default());
            app.manage(meeting::MeetingRec::default());
            // a `--screenshot` run: the window and the commands, none of the work in the background, then its picture
            if let Some(out) = screenshot::target() {
                #[cfg(target_os = "macos")]
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                screenshot::take(app.handle().clone(), out.clone());
                return Ok(());
            }
            anywhere::apply(app.handle());
            dictation::clear_old(app.handle()); // the speech models from before transcribe.cpp, which nothing loads anymore
            reattach(app.handle());
            std::thread::spawn(host::refresh); // a new Relay restarts this Mac's relay-server on its own binary
            orch::flush_all(app.handle()); // briefs and reports that waited while the app was closed
            orch::recover(app.handle()); // workers whose agent went meanwhile, validations that were cut off
            orch::watch(app.handle()); // workers stuck on a card or without output
            automations::start(app.handle()); // the automations' schedules
            actions::start(app.handle());
            share::start(app.handle()); // the conversations shared with the phone, offered on the machines it is paired on
            awake::start(app.handle());
            retry::start(app.handle());
            vaultsync::start(app.handle());
            slack::boot(app.handle()); // Socket Mode, when a Slack workspace is connected
            mentions::boot(app.handle()); // GitHub and Linear mentions, polled when switched on
            watch::start(app.handle()); // the notes changed outside Relay: an open page merges them, the Pages tab redraws
            // another Relay on this machine changed the UI state (a development build next to the app): the windows follow
            let ui = app.handle().clone();
            uistate::follow(data_dir(app.handle()).join("ui-state.json"), move |key, value, gone| {
                if !gone.is_empty() { uilog::log(&ui, "outside", &gone_line("another process", &gone)); }
                ui.emit("ui-state", json!({"key": key, "value": value, "from": "outside"})).ok();
            });
            updater::start(app.handle());
            refresh_index(app.handle());
            #[cfg(feature = "selftest")]
            selftest::start(app.handle());
            // the work machines: their conversations back, then their cards every second (only when there are machines),
            // and every 5 s the conversations its phone started there and the orchestrator's workers there
            let h = app.handle().clone();
            std::thread::spawn(move || {
                reattach_remote(&h);
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    if h.state::<App>().settings.lock().unwrap()["machines"].as_array().is_some_and(|m| !m.is_empty()) { reattach_remote(&h); orch::sync(&h); }
                }
            });
            // each machine on a thread of its own: one that sleeps takes seconds to fail, the others' cards do not wait
            let h = app.handle().clone();
            std::thread::spawn(move || loop {
                let s = h.state::<App>().settings.lock().unwrap().clone();
                for m in h.state::<App>().machines.to_poll(&s) {
                    let h = h.clone();
                    std::thread::spawn(move || h.state::<App>().machines.poll(&m));
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            });
            // the work machines' claude.ai logins, each every 5 minutes, on a thread of their own (a read waits for
            // Anthropic there): the accounts a conversation there picks from (session/account.rs account_there)
            let h = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(10));
                let st = h.state::<App>();
                let s = st.settings.lock().unwrap().clone();
                let Ok(p) = agents::get("claude") else { continue };
                for id in st.machines.logins_due(&s) { session::read_there(&st, p, &id).ok(); }
            });
            // the mirrors: a round every 5 s, or every so many minutes when the machine is set so (mirror::every), for
            // each machine that has one (not one for shared vaults only: nothing of
            // this Mac's goes there, not even the profile) and answers, on a thread of their own so a
            // first big copy never holds up the cards
            // With each round, how this Mac starts its agents there (when it changed), so its phone can start conversations
            // there while this Mac is closed (relay-server's `start`)
            let h = app.handle().clone();
            let mut profiles: HashMap<String, String> = HashMap::new();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let st = h.state::<App>();
                let s = st.settings.lock().unwrap().clone();
                let vault = s["vault"].as_str().unwrap_or("").to_string();
                for m in machines::runners(&s) {
                    let id = m["id"].as_str().unwrap_or("");
                    let Some(info) = st.machines.seen.lock().unwrap().get(id).filter(|x| x.error.is_none()).and_then(|x| x.info.clone()) else { continue };
                    let client = st.machines.client(m);
                    if st.mirrors.due(m) { st.mirrors.round(&data_dir(&h), m, &client, &info, &vault); }
                    let Ok(p) = agents::get("claude") else { continue };
                    let notify = mirror::key(&data_dir(&h), id).map(|k| ntfy_url(&k)).unwrap_or_default();
                    let eb = env_of(&h, &st, p);
                    let others: serde_json::Map<String, Value> = agents::enabled(&s).into_iter().filter(|a| a.id() != p.id() && a.caps().remote)
                        .map(|a| { let e = env_of(&h, &st, a); (a.id().to_string(), agent_profile(a, e.opts, e.grants, session::switch_of(&s, a, &Value::Null))) }).collect();
                    let mut profile = machine_profile(eb.opts, eb.grants, json!(others), &info, &notify, session::switch_of(&s, p, &Value::Null));
                    if !vault.is_empty() { profile["orch"] = orch::profile(&h, &vault, &s); }
                    let text = profile.to_string();
                    if profiles.get(id) != Some(&text) && client.profile_put(&profile).is_ok() { profiles.insert(id.into(), text); }
                }
            });
            // the shared vaults on a server (shared_vaults.rs): a round every 10 s for each, or at once after one was made
            // or joined; the team's changes coming in make the sidebar read the vaults again
            let h = app.handle().clone();
            std::thread::spawn(move || {
                let mut next = std::time::Instant::now();
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    // the live channels follow the list at once (a workspace made, joined or left)
                    { let st = h.state::<App>(); let list = shared_vaults::list(&st.settings.lock().unwrap()); st.shared.keep_live(&h, &data_dir(&h), &list, &st.machines.id); }
                    if !shared_vaults::asked() && std::time::Instant::now() < next { continue; }
                    next = std::time::Instant::now() + std::time::Duration::from_secs(10);
                    let s = h.state::<App>().settings.lock().unwrap().clone();
                    // a thread per vault: a server that hangs holds up only its own vault (a round of it still running
                    // skips this one)
                    for v in shared_vaults::list(&s) {
                        let h = h.clone();
                        std::thread::spawn(move || {
                            let st = h.state::<App>();
                            let listed = || shared_vaults::find(&st.settings.lock().unwrap(), &v.id).is_ok();
                            let Some(r) = st.shared.round(&data_dir(&h), &v, &st.machines.id, &sys_name(), &listed) else { return };
                            // its server was made an organisation by an admin on another Mac: this one follows
                            if r.team && !v.team { team::adopt(&h, &v); }
                            shared_vaults::skills_shared(&h, &v.folder);
                            tell_mentions(&h, &v);
                            // a card came in or went out: the index here follows (it does not sync)
                            if r.pulled + r.pushed > 0 || !std::path::Path::new(&v.folder).join("System/rules/core/work-state.md").is_file() {
                                shared_vaults::index_shared(&h, &v.folder);
                            }
                            h.emit("shared-vaults", serde_json::to_value(&*st.shared.status.lock().unwrap()).unwrap_or_default()).ok();
                            if r.pulled > 0 { h.emit("vault-pulled", ()).ok(); }
                        });
                    }
                }
            });
            tray::init(app.handle())?;
            // the installer registers relay:// (bundle config), a `tauri dev` build registers itself
            #[cfg(all(windows, debug_assertions))]
            app.deep_link().register_all().ok();
            let handle = app.handle().clone();
            // a join link (relay://join?server=…: a workspace invite, a team server's invite or sign-in link, a pairing
            // line) opens Organisations and servers › Join with the link filled in; nothing connects until the user does
            app.deep_link().on_open_url(move |e| {
                let urls: Vec<String> = e.urls().iter().map(|u| u.to_string()).collect();
                // Notion back from Sign in with Notion: Settings › Integrations › Notion says how it went
                if let Some(url) = urls.iter().find(|u| notion::is_callback(u)).cloned() {
                    open_settings(&handle, Some("integrations"));
                    notion_signed_in(&handle, url);
                    return;
                }
                windows::show_active(&handle);
                if let Some(link) = urls.into_iter().find(|u| relay_remote::proto::join_parts(u).is_some()) {
                    shared_vaults::invite_opened(link);
                    open_settings(&handle, Some("servers:join"));
                    // a ping: Settings takes the link from shared_vault_pending_invite, the one place it is kept
                    handle.emit("vault-invite", ()).ok();
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![search_chats, shared_doc_absorb, shared_doc_open, page_history, page_restore, page_comments, page_comment, workspace_inbox, shared_doc_edit, shared_awareness, shared_vaults::shared_vault_docs, shared_vaults::shared_vault_admin, snapshot, webview_theme, ui_state_get, ui_state_init, ui_state_set, uilog::ui_state_log, chat_projects, favicons, project_icons, set_project_icon, find_icon_sites, capture_vault, page_action, change_record, changes_list, change_keep, change_undo, change_resolve, project_repos, set_project_repos, migrate_project, move_chat_workspace, ignore_repo, open_settings_window, updater::updates_status, updater::updates_check, updater::updates_install, updater::agent_updates, updater::agent_update, usage_tokens, usage_limits, agents_status, conversation_pin, set_conversation_pin, conversation_answers, set_conversation_answers, conversation_account, agent_commands, chat_providers, agent_login, send, side_question, remote_control, ai_title, stop, orch_workers, orch_stop, orch_dispatch_ticket, pipeline_repos, cloudbuild_detect, orch_message, orch_answer, orch_ask_report, orch_restart, orch_pr, orch_board, orch_adopt, orch_republish, orch_pipe_say, orch_pipe_reset, orch_reset, automations::automations, automations::automation_run, automations::automation_next, drop_worktrees, share_worktrees, trash_conversation, git_repos, git_stage, git_discard, git_commit, git_log, git_show, git_pull, git_push, file_roots, list_dir, read_file_text, chats, bg, app_sids, activity, history_sid, history, file_fetch, running, subagents, agent_history, pending, answer, agents, app_sessions, open_terminal, get_settings, set_settings, pick_folder, pick_path, files::pick_files, files::read_image, files::open_file, files::pasted_files, files::copy_text, vault_status, extra_vaults_status, detect_vault, check_vault, create_default_vault, reminder, reminder_add, ui_lang, ui_locale, integration_status, integration_has_token, integration_token, integration_call, notion_add, notion_remove, notion_oauth_client, notion_oauth_start, integration_upload, integration_thumb, open_viewer, ticket_pictures, integration_mcp, integration_import, read_note, note_by_event, note_home, write_note, property_values, create_note, create_context, create_project, project_kinds, set_project_state, project_row, vault_check, vault_garden, garden_ask, garden_about, vault_repair_preview, vault_repair, tidy_preview, tidy_apply, tidy_undo, free_page_name, attach_copy, attach_save, attach_dest, embed_info, duplicate_note, move_path, trash_path, restore_path, vault_notes, related_notes, github_status, gcloud_status, github_prs, github_pr, mail_list, mail_read, mail_seen, mail_move, mail_tool, ai_write, github_pr_files, github_pr_review, mail_test, mail_connect, mail_forget, calendar_connect, calendar_meetings, calendar_days, notify::notify, notify::record_nudge, notify::record_nudge_now, actions::action_config, actions::set_action_config, pty::pty_spawn, pty::pty_write, pty::pty_resize, pty::pty_kill, quick_capture_save, inbox_list, inbox_home, note_types, inbox_propose, inbox_accept, anywhere::quick_capture_hide, machine_pair, machine_pair_phone, machine_status, machine_forget, chat_machines, set_machine_mirror, set_machine_hosts, mirror_status, mirror_allow_deletes, mirror_restore_held, mirror_progress, move_conversation, server_setup, machine_update, team_server_update, team_server_info, machine_agent_update, team_server_agent_update, server_login, machine_git::machine_github, machine_git::machine_github_connect, machine_git::machine_github_poll, machine_git::machine_github_disconnect, machine_git::machine_repos, machine_git::machine_repo_push, machine_git::machine_repo_to_mac, machine_git::machine_repo_ensure, host_status, host_set, host_pair, machines_list, set_machines_default, retry::retries, retry::retry_cancel, vaultsync::vault_sync, vaultsync::set_vault_sync, shared_vaults::shared_vaults_status, shared_vaults::shared_vault_create, shared_vaults::shared_vault_join, shared_vaults::shared_vault_invite, shared_vaults::shared_vault_info, shared_vaults::shared_vault_invite_revoke, shared_vaults::shared_vault_remove, shared_vaults::shared_vault_held, shared_vaults::shared_vault_recovery, shared_vaults::shared_vault_trust, shared_vaults::shared_vault_add, shared_vaults::shared_vault_pending_invite, team::team_login, team::team_convert_check, team::team_convert, team::team_me, team::team_open, team::team_create, team::team_call, team::team_peek, team::team_link, team::team_logout, sso::sso_cancel, notes_graph, notes_linked, notes_collection, views_list, view_save, view_delete, note_rail, find_notes, note_times, note_icons, note_templates, new_from_template, daily_note, favourites, set_favourites, note_touches, dictation::dictation_models, dictation::dictation_diarizer, dictation::dictation_model, dictation::dictation_download, dictation::dictation_delete, dictation::dictation_start, dictation::dictation_stop, dictation::dictation_cancel, meeting::meeting_record_start, meeting::meeting_record_stop, meeting::meeting_record_retry, meeting::meeting_import, phone_recording::phone_recordings, phone_recording::phone_recording_join, phone_recording::phone_recording_done, meeting::meeting_kept, meeting::meeting_kept_discard, meeting::meeting_record_cancel, tray::tray_recording, anywhere::dictation_access, anywhere::dictation_ask_access, anywhere::dictation_pause_shortcuts, permissions::permissions, permissions::permissions_open, plugins::plugins_list, plugins::plugin_secret, plugins::plugin_forget, plugins::plugin_test, plugins::plugin_view, plugins::plugin_call, plugins::plugin_import_list, plugins::plugin_import, design::design_show, design::design_bounds, design::design_hide, share::phone_share, share::phone_shared, share::today_sync, share::phone_work_wanted, share::phone_work_put, github_pr_merge, windows::active_window, windows::new_window, windows::window_answer, agent_skills, agent_reload, agent_plugins, agent_mcp, task_stop, task_output, slack::slack_manifest, slack::slack_status, slack::slack_connect, slack::slack_disconnect, slack::slack_channels, slack::slack_person, slack::slack_post])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        // a click on the Dock icon brings the window used last back (the main one may be hidden)
        .run(|app, e| match e {
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => { windows::show_active(app); }
            tauri::RunEvent::Exit => { meeting::quit(app); slack::stop(); quit(app); pty::kill_all(app); plugins::kill_all(app); dictation::unload(app); }
            _ => {}
        });
}


#[cfg(test)]
mod lang_tests {
    use super::*;
    #[test]
    fn every_native_string_has_all_languages() {
        for (k, row) in TEXT { assert!(row.iter().all(|s| !s.is_empty()), "{k}"); }
        assert_eq!(tr("fr", "settings"), "Réglages…");
        assert_eq!(tr_v("de", "err.override", "x"), "Ungültige Zuordnung 'x'");
    }
    #[test]
    fn files_is_off_until_switched_on() {
        assert!(!files_on(&norm(json!({}))));
        assert!(!files_on(&norm(json!({"experimental": "yes"}))));
        assert!(files_on(&norm(json!({"experimental": {"files": true}}))));
        assert!(!mentions_on(&norm(json!({}))), "mentions (beta) is off until switched on in Labs");
        assert!(mentions_on(&norm(json!({"experimental": {"mentions": true}}))));
        assert!(norm(json!({}))["experimental"]["automations"] == false, "automations (beta) is off until switched on in Labs");
        assert!(norm(json!({"experimental": {"automations": true}}))["experimental"]["automations"] == true);
        // one on a machine that is not paired any more runs here again
        assert_eq!(norm(json!({"automations": {"P": [{"id": "a", "machine": "gone"}]}}))["automations"]["P"][0]["machine"], "");
    }
    #[test]
    fn language_from_settings_or_system() {
        assert_eq!(ui_lang_of(&norm(json!({"language": "de"}))), "de");
        assert_eq!(norm(json!({"language": "xx"}))["language"], "system");
        assert!(LANGS.contains(&ui_lang_of(&norm(json!({})))));
        assert!(ui_locale_of(&norm(json!({"language": "nl"}))).starts_with("nl"));
        set_cur_lang("fr"); assert_eq!(trc("err.no_pr"), "PR introuvable"); set_cur_lang("en");
        println!("system locales: {:?}, ui language: {}", sys_locale::get_locales().collect::<Vec<_>>(), ui_lang_of(&norm(json!({}))));
    }
}


#[cfg(test)]
mod pending_tests {
    use super::*;
    #[test]
    fn a_machine_card_the_mac_also_has_shows_once() {
        let mac = vec![json!({"id": "aaa", "project": "c:1", "request_id": "r1"})];
        let machine = vec![
            json!({"id": "bbb", "project": "c:1", "request_id": "r1"}), // the same request, the server's id
            json!({"id": "ccc", "project": "c:1", "request_id": "r2"}), // one the Mac does not follow
            json!({"id": "ddd", "project": "c:2"}),                     // no request id: never merged away
        ];
        let ids: Vec<_> = merge_cards(mac, machine).iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(ids, ["aaa", "ccc", "ddd"]);
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;
    #[test]
    fn menu_shortcuts_from_settings_parse_and_bad_ones_drop_out() {
        // the bindings Settings › Shortcuts writes, as build_menu hands them to the menu
        for b in ["meta+KeyT", "meta+Comma", "alt+shift+meta+KeyN", "ctrl+F5", "alt+meta+KeyT", "shift+meta+KeyT"] {
            assert!(b.replace("meta", "super").parse::<muda::accelerator::Accelerator>().is_ok(), "{b}");
        }
        let s = norm(json!({"shortcuts": {"app.quickAsk": ["meta+KeyJ"], "bad": "x", "long": ["a", "b", "c", "d"]}}));
        assert_eq!(s["shortcuts"], json!({"app.quickAsk": ["meta+KeyJ"]}));
        assert_eq!(norm(json!({}))["shortcuts"], json!({}));
    }
}

#[cfg(test)]
mod index_tests {
    use super::*;
    #[test]
    fn a_vault_with_its_own_index_script_runs_that_one() {
        let dir = std::env::temp_dir().join(format!("relay-index-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (own, bundled) = (dir.join("build-index.py"), PathBuf::from("/app/build-index.py"));
        assert_eq!(index_script(own.clone(), Some(bundled.clone())), None, "no script, nothing runs");
        std::fs::write(&own, include_str!("../resources/default-vault/System/scripts/build-index.py")).unwrap();
        assert_eq!(index_script(own.clone(), Some(bundled.clone())), Some(bundled.clone()), "a starter copy gets the app's");
        std::fs::write(&own, "laatst = scalar(fm, \"laatst\", rel, warnings)\n").unwrap();
        assert_eq!(index_script(own.clone(), Some(bundled)), Some(own), "an own script runs as is");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod machine_tests {
    use super::*;
    #[test]
    fn a_machine_profile_keeps_mail_and_accounts_here() {
        let info = relay_remote::proto::Info { work: "/w/abc".into(), ..Default::default() };
        let p = machine_profile(json!({"account": "/a", "accounts": [{"dir": "/a"}], "active": "/a", "permission": "plan"}), agent_core::Grants { mail: true, ..Default::default() }, json!({"codex": {}}), &info, "https://ntfy.sh/t", relay_remote::proto::Switch { auto: true, retry: false });
        assert_eq!(p["notify"], "https://ntfy.sh/t");
        assert_eq!(p["switch"], json!({"auto": true, "retry": false}));
        let url = ntfy_url(&"a".repeat(64));
        assert!(url.starts_with("https://ntfy.sh/relay-") && url.len() == "https://ntfy.sh/relay-".len() + 32 && url != ntfy_url(&"b".repeat(64)));
        assert_eq!(p["opts"]["permission"], "plan");
        assert!(p["opts"]["account"].is_null() && p["opts"]["accounts"].is_null() && p["opts"]["active"].is_null());
        // a relay-server from before `grants` reads them from `opts`
        assert_eq!(p["opts"]["mail"].as_bool(), Some(false));
        assert_eq!(p["grants"]["mail"].as_bool(), Some(false)); // the mail tools are answered here
        let args: Vec<&str> = p["args"].as_array().unwrap().iter().filter_map(|a| a.as_str()).collect();
        assert_eq!(args[..2], ["--add-dir", "/w/abc/context"]);
        assert!(args.iter().any(|a| a.contains("/w/abc/memory"))); // the vault's memory: it runs in the vault there
        assert_eq!(p["env"], json!([["CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD", "1"]]));
        assert_eq!(p["agents"], json!({"codex": {}}));
        let c = agent_profile(agents::get("codex").unwrap(), json!({"active": "/c", "accounts": [{"dir": "/c"}], "sandbox": "read-only"}), agent_core::Grants { mail: true, ..Default::default() }, Default::default());
        assert_eq!((&c["opts"], &c["grants"]["mail"]), (&json!({"sandbox": "read-only"}), &json!(false)));
        assert!(c["models"].is_array() && !c["efforts"].as_array().unwrap().is_empty());
    }
    #[test]
    fn an_agent_under_a_broker_or_the_app_is_the_apps_own() {
        let ps = "  500     1 /Applications/Relay.app/Contents/MacOS/relay\n  501   500 /Applications/Relay.app/Contents/MacOS/relay --broker /tmp/a.sock {\"program\":\"claude\"}\n  502   501 /usr/bin/claude -p --input-format stream-json\n  600   400 /usr/bin/claude\n  601   500 /usr/bin/claude -p\n";
        assert_eq!(apps_own(ps, 500), [501, 502, 601].into_iter().collect());
        assert!(apps_own("", 500).is_empty());
    }
    #[test]
    fn a_conversation_this_macs_server_runs_is_no_terminal_session() {
        let work = std::path::Path::new("/Users/k/Library/Application Support/relay-server/work");
        assert!(runs_for_server(&json!({"cwd": "/Users/k/Library/Application Support/relay-server/work/ab12/vault"}), work));
        assert!(!runs_for_server(&json!({"cwd": "/Users/k/vault"}), work));
        assert!(!runs_for_server(&json!({"cwd": "/Users/k/Library/Application Support/relay-server/workshop"}), work));
        assert!(!runs_for_server(&json!({}), work));
    }
}

#[cfg(test)]
mod curl_tests {
    // the curl config round trip: a JSON body with quotes, backslashes and a newline escape arrives byte for byte
    #[test]
    fn curl_config_keeps_the_body_intact() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let body = r#"{"t":"a \"b\" c\\d\n","n":1}"#;
        let cfg = format!("globoff\nurl = {}\nrequest = PATCH\nheader = {}\ndata-binary = {}\n",
            super::providers::curl_quote(&format!("http://{}/tasks/1?filter[x]=1", l.local_addr().unwrap())), super::providers::curl_quote("X-Auth-Token: t-1"), super::providers::curl_quote(body));
        let mut ch = std::process::Command::new("/usr/bin/curl").args(["-sS", "-K", "-"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        ch.stdin.take().unwrap().write_all(cfg.as_bytes()).unwrap();
        let (mut s, _) = l.accept().unwrap();
        let mut buf = vec![0; 4096];
        let mut got = String::new();
        while !got.ends_with(body) { let n = s.read(&mut buf).unwrap(); if n == 0 { break; } got += &String::from_utf8_lossy(&buf[..n]); }
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap();
        ch.wait().unwrap();
        assert!(got.starts_with("PATCH /tasks/1?filter[x]=1 HTTP/1.1"), "{got}");
        assert!(got.contains("X-Auth-Token: t-1\r\n"), "{got}");
        assert!(got.ends_with(body), "{got}");
    }
}

#[cfg(test)]
mod github_tests {
    #[test]
    fn checkouts_are_found_by_their_origin() {
        let d = std::env::temp_dir().join(format!("relay-checkouts-{}", std::process::id()));
        let repo = |p: &str, url: &str| {
            std::fs::create_dir_all(d.join(p).join(".git")).unwrap();
            std::fs::write(d.join(p).join(".git/config"), format!("[core]\n\tbare = false\n[remote \"origin\"]\n\turl = {url}\n")).unwrap();
        };
        repo("shop", "git@github.com:Acme/Shop.git");
        repo("sites/repos/blog", "https://github.com/acme/blog");
        repo("sites/repos/shop-copy", "https://github.com/acme/shop");
        let s = |p: &str| d.join(p).to_string_lossy().into_owned();
        let found = super::checkouts_in(&[(s("sites"), "Sites".into()), (s("shop"), "Shop".into())]);
        assert_eq!(found["acme/shop"], (s("shop"), "Shop".to_string()), "a checkout listed by itself wins");
        assert_eq!(found["acme/blog"], (s("sites/repos/blog"), "Sites".to_string()), "two levels into a folder");
        assert_eq!(found.len(), 2);
        std::fs::remove_dir_all(d).ok();
    }
    // against the vault in $VAULT, skipped without it
    #[test]
    fn repo_projects_maps_folders_of_checkouts() {
        let Ok(v) = std::env::var("VAULT") else { return };
        if super::brain(&v).is_none() { return; }
        let m = super::repo_projects(&v);
        assert_eq!(m.get("acme/craft-harbor").map(String::as_str), Some("Website Onderhoud"));
        println!("{} repos mapped", m.len());
    }
}

#[cfg(test)]
mod mail_tests {
    #[test]
    fn only_the_apps_own_pages_navigate() {
        let ok = |u: &str| super::nav_internal(&u.parse().unwrap());
        for u in ["tauri://localhost/index.html", "http://localhost:1420/", "about:srcdoc", "about:blank", "ipc://localhost/x", "relay-plugin://localhost/garmin/3", "relay-artifact://localhost/tmp/page.html?theme=dark"] { assert!(ok(u), "{u}"); }
        for u in ["https://example.com/", "http://localhost.evil.com/", "http://localhost:1420@evil.com/", "http://localhost:4600/", "http://127.0.0.1:1420/",
                  "asset://localhost/x", "data:text/html,<b>x</b>", "file:///etc/passwd", "javascript:alert(1)", "mailto:a@b.c", "relay-plugin://evil.com/x", "relay-artifact://evil.com/x",
                  "https://tauri.localhost/", "http://tauri.localhost:4600/", "http://tauri.localhost.evil.com/", "http://x.tauri.localhost/"] { assert!(!ok(u), "{u}"); }
        assert_eq!(ok("http://tauri.localhost/settings.html"), cfg!(windows));
    }
    #[test]
    fn windows_has_the_same_policy_with_its_own_addresses() {
        let csp = |conf: &str| serde_json::from_str::<serde_json::Value>(conf).unwrap()["app"]["security"]["csp"].as_str().unwrap().to_string();
        let mut mac = csp(include_str!("../tauri.conf.json"));
        for scheme in ["relay-file", "relay-plugin", "relay-artifact"] { mac = mac.replace(&format!("{scheme}:"), &format!("http://{scheme}.localhost")); }
        assert_eq!(csp(include_str!("../tauri.windows.conf.json")), mac);
    }
    #[test]
    fn old_mail_settings_heal_and_bad_ones_fail() {
        use serde_json::json;
        // a himalaya account name from before is no email: it falls back to the first account
        let s = super::norm(json!({"mail": {"on": true, "account": "work"}}));
        assert_eq!((s["mail"]["accounts"].clone(), s["mail"]["account"].clone()), (json!([]), json!("")));
        let a = |e: &str| json!({"email": e, "keychain_service": "svc", "keychain_account": "acc"});
        let kept = super::norm(json!({"mail": {"account": "x@example.com", "accounts": [a("x@example.com")]}}));
        assert_eq!(kept["mail"]["account"], "x@example.com");
        let ok = |accts: Vec<serde_json::Value>, cur: &str| super::mail_settings_ok(&json!({"account": cur, "accounts": accts}));
        assert!(ok(vec![a("x@example.com"), a("z@example.com")], "z@example.com") && ok(vec![], ""));
        assert!(!ok((0..6).map(|i| a(&format!("u{i}@example.com"))).collect(), ""));
        assert!(!ok(vec![a("x@example.com"), a("X@example.com")], ""), "the same email twice");
        assert!(!ok(vec![a("x@example.com")], "other@example.com"), "a sidebar account that is not configured");
    }
}

#[cfg(test)]
mod terminal_tests {
    // "auto" takes the first installed terminal in TERMINALS order, an explicit choice stays even when not installed
    #[test]
    fn terminal_choice() {
        use super::terminal_of;
        assert_eq!(terminal_of("auto", |a| a == "WezTerm" || a == "Terminal"), "wezterm");
        assert_eq!(terminal_of("auto", |a| a == "iTerm" || a == "WezTerm"), "iterm");
        assert_eq!(terminal_of("auto", |_| false), "terminal");
        assert_eq!(terminal_of("iterm", |_| false), "iterm");
        assert_eq!(terminal_of("bogus", |_| true), "terminal");
    }
}

#[cfg(all(test, unix))]
mod path_tests {
    #[test]
    fn a_shell_that_hangs_gives_no_path_instead_of_waiting() {
        let d = std::env::temp_dir().join(format!("relay-shell-path-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let sh = |name: &str, body: &str| {
            let p = d.join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            crate::platform::set_mode(&p, 0o755).unwrap();
            p.to_string_lossy().into_owned()
        };
        assert_eq!(super::shell_path(&sh("fine", "echo hello; printf '\\n/a:/b'"), std::time::Duration::from_secs(30)).as_deref(), Some("/a:/b"));
        let t = std::time::Instant::now();
        assert_eq!(super::shell_path(&sh("hangs", "exec sleep 60"), std::time::Duration::from_millis(300)), None);
        assert!(t.elapsed().as_secs() < 30);
        std::fs::remove_dir_all(&d).ok();
    }
}
#[cfg(test)]
mod ttl_tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn ttl_cached_answers_within_the_ttl_and_refreshes_after() {
        let slot = Mutex::new(None);
        let n = std::cell::Cell::new(0);
        let make = || { n.set(n.get() + 1); json!(n.get()) };
        assert_eq!(ttl_cached(&slot, Duration::from_secs(60), make), json!(1));
        assert_eq!(ttl_cached(&slot, Duration::from_secs(60), make), json!(1));
        assert_eq!(ttl_cached(&slot, Duration::ZERO, make), json!(2));
    }
}

#[cfg(test)]
mod merge_tests {
    use super::*;
    #[test]
    fn a_window_saves_only_what_it_changed() {
        let base = json!({"theme": "dark", "automations": {}, "pipelines": {"Kestrel": {"paused": false, "max": 2}}, "notion": {"Kestrel": {"id": "1"}}});
        // meanwhile: an automation made, the pipeline paused, a workspace signed in to
        let now = json!({"theme": "dark", "automations": {"Kestrel": [{"id": "a"}]}, "pipelines": {"Kestrel": {"paused": true, "max": 2}}, "notion": {"Kestrel": {"id": "1"}}, "integrations": {"notion": {"on": true}}});
        let mut next = base.clone();
        next["theme"] = json!("light");
        next["pipelines"]["Kestrel"]["max"] = json!(3);
        next["notion"].as_object_mut().unwrap().remove("Kestrel");
        next["integrations"] = json!({"buddy": {"on": true}});
        assert_eq!(super::merged(&base, next, &now), json!({"theme": "light", "automations": {"Kestrel": [{"id": "a"}]},
            "pipelines": {"Kestrel": {"paused": true, "max": 3}}, "notion": {}, "integrations": {"notion": {"on": true}, "buddy": {"on": true}}}));
        assert_eq!(super::merged(&base, base.clone(), &now), now);
    }
    #[test]
    fn the_repos_merge_method_squash_first() {
        assert_eq!(merge_flag(&json!({"allow_squash_merge": true, "allow_merge_commit": true})), Ok("--squash"));
        assert_eq!(merge_flag(&json!({"allow_squash_merge": false, "allow_merge_commit": true, "allow_rebase_merge": true})), Ok("--merge"));
        assert_eq!(merge_flag(&json!({"allow_rebase_merge": true})), Ok("--rebase"));
        assert!(merge_flag(&json!({})).is_err());
    }
}
