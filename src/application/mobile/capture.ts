import { canCapture, captureMessage, type CaptureTarget } from "../../domain/mobile/capture";
import type { Img } from "../../domain/conversations/types";
import { captureUpload } from "../../infrastructure/mobile";
import { prepImages, releaseImages } from "../conversations/images";
import { makeStore } from "../make-store";
import { t } from "../../shared/i18n";
import { deliver } from "./phone";
import { cancelVoice, startVoice, stopVoice, useVoiceStore, type Sink } from "./voice";

// The Capture sheet (the mic in the middle of the tab bar): words (dictated or typed), photos, and where they go.
// sent: the server's path per photo (by its blob url), so a retry after a failure does not upload again.
type CaptureState = {
  open: boolean;
  text: string;
  photos: Img[];
  target: CaptureTarget;
  sent: Record<string, string>;
  busy: boolean;
  error: string;
};
const fresh = (): CaptureState => ({
  open: false,
  text: "",
  photos: [],
  target: "agent",
  sent: {},
  busy: false,
  error: "",
});
export const useCaptureStore = makeStore<CaptureState>(fresh);
const set = useCaptureStore.setState;
const get = useCaptureStore.getState;

const field: Sink = {
  read: () => get().text,
  write: text =>
    set(draft => {
      draft.text = text;
    }),
  alive: () => get().open,
};

/** Open the sheet, with what `hideCapture` kept, and start listening at once. */
export function openCapture() {
  set(draft => {
    draft.open = true;
  });
  void startVoice(field);
}

/** Put it away without losing anything (a tap beside the sheet, back): the mic stops, the words and photos are there
 *  the next time it opens. */
export function hideCapture() {
  void cancelVoice();
  set(draft => {
    draft.open = false;
  });
}

/** Cancel, or sent: the mic stops, the photos' urls are freed, what was typed goes. */
export function closeCapture() {
  void cancelVoice();
  releaseImages(get().photos);
  set(draft => {
    Object.assign(draft, fresh());
  });
}

/** The mic button: pause what listens, or resume after what the field holds now. */
export const toggleVoice = () => void (useVoiceStore.getState().state === "off" ? startVoice(field) : stopVoice());

export const setText = field.write;
export const setTarget = (target: CaptureTarget) =>
  set(draft => {
    draft.target = target;
  });

/** Photos from the camera or the gallery, as the composer takes them. */
export async function addPhotos(files: File[]) {
  const photos = await prepImages(files);
  set(draft => {
    draft.photos.push(...photos);
  });
}
export function removePhoto(i: number) {
  const gone = get().photos[i];
  if (!gone) return;
  releaseImages([gone]);
  set(draft => {
    draft.photos.splice(i, 1);
  });
}

/** The main button: the photos to the machine, then the words as a new conversation (an instruction to the agent for
 *  Vault inbox, Reminder and Ticket) that opens. A failure stays on the sheet with its reason. */
export async function sendCapture() {
  const { text, photos, target, busy } = get();
  if (busy || !canCapture(text, photos.length)) return;
  void cancelVoice();
  set(draft => {
    Object.assign(draft, { busy: true, error: "" });
  });
  try {
    const paths: string[] = [];
    for (const [i, photo] of photos.entries()) {
      const path =
        get().sent[photo.url] ?? (await captureUpload(`capture-${Date.now()}-${i + 1}.${ext(photo.mt)}`, photo.data));
      paths.push(path);
      set(draft => {
        draft.sent[photo.url] = path;
      });
    }
    const title = text.trim() || t("phone.capture.title");
    await deliver(captureMessage(target, text, paths), title, null);
    closeCapture();
  } catch (error) {
    set(draft => {
      draft.error = error instanceof Error ? error.message : typeof error === "string" ? error : JSON.stringify(error);
    });
  } finally {
    set(draft => {
      draft.busy = false;
    });
  }
}
const ext = (mt: string) => (mt.split("/")[1] ?? "jpg").replace("jpeg", "jpg");
