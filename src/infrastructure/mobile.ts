import { invoke } from "@tauri-apps/api/core";
import { onBackButtonPress } from "@tauri-apps/api/app";
import { getCurrent, onOpenUrl } from "@tauri-apps/plugin-deep-link";
import { cancel, checkPermissions, Format, requestPermissions, scan } from "@tauri-apps/plugin-barcode-scanner";
import type { Work } from "../domain/mobile/work";
import type { PhoneConversation, PhoneMachine, PhonePush, PhoneServer } from "../domain/mobile/types";
import type { ServerLogin } from "../domain/mobile/usage";
import { authenticate as askUser } from "@tauri-apps/plugin-biometric";
import type { LockMode } from "../domain/mobile/lock";
import type { WidgetMeeting } from "../domain/mobile/widget";
import type { PhoneToday, TodayCommand, TodayResult } from "../domain/mobile/today";

// The phone's own commands (mobile/src-tauri). The conversation commands have the desktop's names and shapes and
// are called through backend.ts; these are what only the phone has.

/** The paired machine; rejects with "not paired yet" before pairing. Opens the laptop's vault there when it is locked. */
export const phoneInfo = () => invoke<PhoneServer>("info");
/** Pair with the line the laptop made (Settings › Machines › Add phone). */
export const phonePair = (line: string, name: string) => invoke<{ info: PhoneServer }>("pair", { line, name });
/** Where the paired machine is (its addresses, the one in use, its notification topic). */
export const phoneMachine = () => invoke<PhoneMachine>("machine");
/** Replace the machine's addresses; rejects when one is not an address or the list is empty. */
export const phoneSetHosts = (hosts: string[]) => invoke("set_hosts", { hosts });
/** The machine's relay-server version (also when it speaks another protocol), the phone's own (`target`), and whether
 *  it takes that as an update. */
export const phoneServerVersion = () => invoke<{ version: string; target: string; update: boolean }>("server_version");
/** Update the machine to the phone's version: it fetches the official release itself. Resolves with the version it went
 *  to, or how many conversations work there (Relay on a Mac, which stops them): it then waits for `force`. */
export const phoneServerUpdate = (force: boolean) =>
  invoke<{ version: string } | { busy: number }>("server_update", { force });
/** The machine's Claude logins with their limits: the last read while it is under 5 minutes old, else a new one (up to
 *  20 s); `fresh` reads anyway. */
export const phoneServerUsage = (fresh = false) => invoke<ServerLogin[]>("server_usage", { fresh });
/** The laptop's conversations running on the machine. */
export const phoneConversations = () => invoke<PhoneConversation[]>("conversations");
/** Close a conversation as the laptop does (stopped, session kept): one shared from the Mac is closed there too. */
export const phoneClose = (project: string) => invoke("close", { project });
/** Scan a QR code with the camera: its text (the pairing line the laptop shows). Rejects when cancelled or refused. */
export async function scanCode() {
  // the camera is asked for the first time it is needed; refused, it is "camera" (the page says what to do)
  if ((await checkPermissions()) !== "granted" && (await requestPermissions()) !== "granted") throw new Error("camera");
  return (await scan({ formats: [Format.QRCode], windowed: false })).content;
}
/** The phone's own prompt for a fingerprint, face or its screen lock; rejects with its `code` ("passcodeNotSet": the phone
 *  has no screen lock). `confirm`: a face that was recognised still takes a tap. */
export const authenticate = (reason: string, confirm: boolean) =>
  askUser(reason, { title: "Relay", allowDeviceCredential: true, confirmationRequired: confirm });
export const lockMode = () => invoke<LockMode>("lock_mode");
export const lockSet = (mode: LockMode) => invoke("lock_set", { mode });
/** The relay:// links that open the app: the one it started with, then each one while it runs. */
export async function onLinks(handler: (url: string) => void) {
  (await getCurrent())?.forEach(handler);
  await onOpenUrl(urls => urls.forEach(handler));
}
/** Close the camera of a scan that runs (its scan rejects as cancelled). */
export const cancelScan = () => cancel();
// one after the other: a sheet closed and another opened at once must not arrive the other way round
let told: Promise<unknown> = Promise.resolve();
const backOurs = (ours: boolean) => (told = told.catch(() => {}).then(() => invoke("back_ours", { ours })));
/** Android's back button: while a handler is registered it replaces the default (leaving the app, which the system
 *  previews under the swipe: `back_ours`). Resolves with the function that gives the default back. */
export const takeBack = async (handler: () => void) => {
  const listener = await onBackButtonPress(() => handler());
  await backOurs(true);
  return async () => {
    await backOurs(false);
    await listener.unregister();
  };
};
/** Follow a conversation without writing to it: what it says from now on comes as `agent` events. */
export const phoneOpen = (project: string) => invoke("open", { project });
/** Write a message to a conversation on the server, started on `model` when it has no agent yet (voice mode's Desk). */
export const phoneSend = (project: string, text: string, model: string) => invoke("send", { project, text, model });
/** Register with the UnifiedPush distributor on the phone (ntfy); the endpoint comes a moment later. */
export const phonePushRegister = () => invoke<PhonePush>("push_register");
/** The endpoint the distributor gave (null before one did, or after it unregistered). */
export const phonePushEndpoint = () => invoke<string | null>("push_endpoint");
/** Tell the machine where to push this phone's notifications ("" removes it). */
export const phonePushSend = (url: string) => invoke("push_send", { url });
/** Voice in the composer (Android's SpeechRecognizer): rejects "permission" (Android asks now) or "unavailable". */
export const speechStart = () => invoke("speech_start");
/** Stop, keeping what was heard; the last words come a moment later in `speechState`. */
export const speechStop = () => invoke("speech_stop");
/** Stop and drop what was heard. */
export const speechCancel = () => invoke("speech_cancel");
/** What was heard so far, whether it still listens, and the error that ended it ("" when none). */
export const speechState = () =>
  invoke<{ text: string; listening: boolean; error: string; speaking?: boolean; presses?: string[] }>("speech_state");
/** Read `text` out loud with the phone's own voice (voice mode); `speechState().speaking` is true until it is said. */
export const speechSpeak = (text: string) => invoke("speech_speak", { text });
/** Hold a media session while voice mode runs, so earbud and remote buttons come in `speechState().presses` (Android). */
export const speechButtons = (on: boolean) => invoke("speech_buttons", { on });
/** Stop reading out loud. */
export const speechHush = () => invoke("speech_hush");
/** What another app shared since the last call (Android's share sheet), as the plugin gives it; null when nothing. */
export const sharePending = () => invoke<unknown>("share_pending");
/** A shared file put in the mirrored vault on the machine: the path its agent reads it at. */
export const shareUpload = (path: string, name: string) => invoke<string>("share_upload", { path, name });
/** Done with a share: its copies go, and with `back` Relay steps back to the app that shared. */
export const shareFinish = (paths: string[], back: boolean) => invoke("share_finish", { paths, back });
/** A photo (base64, as `prepImages` makes it) put in the mirrored vault on the machine: the path its agent reads it at. */
export const captureUpload = (name: string, data: string) => invoke<string>("capture_upload", { name, data });
/** Hand the home-screen widgets the numbers the list shows (needs you, working, the one conversation to open or null). */
export const widgetSet = (needs: number, working: number, key: string | null) =>
  invoke("widget_set", { needs, working, key });
/** Hand the "Next meeting" widget the meeting to show (null: none within a day) and when the Mac last published it. */
export const widgetMeetingSet = (meeting: WidgetMeeting | null, updated: number) =>
  invoke("widget_meeting", { meeting, updated });
/** The direct share targets Android's share sheet shows (ids and labels, in order). */
export const shareTargets = (ids: string[], labels: string[]) => invoke("share_targets", { ids, labels });
/** The Mac's pipelines as it last published them: `work` is left out when `rev` is the one the phone has, null before the
 *  Mac published any. */
export const phoneWorkGet = (rev: number) => invoke<{ rev: number; work?: Work | null }>("work_get", { rev });
/** A command for a pipeline, signed on the phone and done by the Mac (`pause`, `ignore`, `unignore`, `answer`, `change`,
 *  `merge`, each with its `project`): what the Mac did, or why not ("the Mac does not answer"). */
export const phoneWorkCmd = (cmd: Record<string, unknown>) => invoke<{ text: string }>("work_cmd", { cmd });
/** What the recorder says: whether it runs, since when (ms), the loudness of the last moments (0 to 1), the meta kept for
 *  the recording that runs, and how many recordings that ended are still on the phone, waiting to be sent. */
export type RecorderState = {
  recording: boolean;
  id: string;
  started: number;
  level: number;
  meta?: unknown;
  pending: number;
};
/** Start recording a meeting (a foreground service); rejects "permission" (Android asks now). */
export const recordStart = () => invoke<{ id: string; started: number }>("record_start");
/** Stop; the audio stays on the phone until `recordSync` has sent it. */
export const recordStop = () => invoke("record_stop");
export const recordState = () => invoke<RecorderState>("record_state");
/** What the phone knows about the recording `id` (marks, notes, the meeting), kept beside its audio. */
export const recordMeta = (id: string, meta: unknown) => invoke("record_meta", { id, meta });
/** Send the closed chunks, and the finished recordings, to the machine's vault; rejects why it could not (its vault is locked). */
export const recordSync = () => invoke<{ busy?: boolean }>("record_sync");
/** The Mac's Today as the paired machine holds it: {snapshot, age (seconds since the Mac published; null before it ever
 *  did), results (what the Mac made of commands), queued (command ids the Mac has not taken yet)}. */
export const phoneToday = () =>
  invoke<{ snapshot: PhoneToday | null; age: number | null; results: TodayResult[]; queued: string[] }>("today");
/** A command for the Mac, queued on the machine until the Mac's next publish takes it. */
export const phoneTodayCommand = (cmd: TodayCommand) => invoke("today_command", { cmd });
