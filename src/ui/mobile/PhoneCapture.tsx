import { useEffect, useRef } from "react";
import {
  addPhotos,
  closeCapture,
  hideCapture,
  removePhoto,
  sendCapture,
  setTarget,
  setText,
  toggleVoice,
  useCaptureStore,
} from "../../application/mobile/capture";
import { startRecording } from "../../application/mobile/record";
import { useVoiceStore } from "../../application/mobile/voice";
import { canCapture, TARGETS } from "../../domain/mobile/capture";
import { Icon } from "../components/Icon";
import { ImageThumbs } from "../components/ImageThumbs";
import { useT } from "../hooks/useT";
import { Label, Sheet, VoiceProblem } from "./PhoneParts";

/** Capture (design: Capture): dictation running as it opens, the words in a box you can type in, photos from the camera
 *  or the gallery, where it goes, one button that says what it does. Closing it drops everything. */
export function CaptureSheet() {
  const { t } = useT();
  const { text, photos, target, busy, error } = useCaptureStore();
  const voice = useVoiceStore(s => s.state);
  const camera = useRef<HTMLInputElement>(null);
  const gallery = useRef<HTMLInputElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  // the box grows with what is said, to eight lines
  useEffect(() => {
    const el = field.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 192)}px`;
  }, [text]);
  const pick = (ref: React.RefObject<HTMLInputElement | null>, label: string, icon: "camera" | "vault") => (
    <button
      className="flex h-11 flex-1 items-center justify-center gap-2 rounded-xl bg-well text-sm font-semibold"
      onClick={() => ref.current?.click()}
    >
      <Icon name={icon} className="glyph size-4.5" />
      {label}
    </button>
  );
  const onFiles = (e: React.ChangeEvent<HTMLInputElement>) => {
    void addPhotos(Array.from(e.target.files ?? []));
    e.target.value = "";
  };
  return (
    <Sheet onClose={hideCapture}>
      <div className="flex items-center justify-between">
        <button className="flex h-11 min-w-16 items-center text-base text-accent-text" onClick={closeCapture}>
          {t("phone.cancel")}
        </button>
        <h2 className="text-lg font-semibold">{t("phone.capture.title")}</h2>
        <span className="min-w-16" />
      </div>
      <div className="flex flex-col gap-2 rounded-2xl border border-separator-strong p-1 focus-within:border-accent">
        <textarea
          ref={field}
          rows={3}
          className="resize-none bg-transparent px-2.5 py-2 text-base leading-snug outline-none placeholder:text-tertiary"
          placeholder={t("phone.capture.placeholder")}
          aria-label={t("phone.capture.placeholder")}
          value={text}
          // typing while it listens would be overwritten by the next words: the mic pauses first
          onFocus={() => voice === "listening" && toggleVoice()}
          onChange={e => setText(e.target.value)}
        />
        <button
          className="flex h-11 items-center gap-2 self-start rounded-full px-3 text-sm font-medium text-secondary"
          aria-label={t(voice === "off" ? "phone.voice" : "phone.voiceStop")}
          aria-pressed={voice !== "off"}
          disabled={voice === "finishing"}
          onClick={toggleVoice}
        >
          <span
            className={`grid size-8 place-items-center rounded-full ${voice === "off" ? "bg-fill-2" : "bg-late text-on-accent"}`}
          >
            <Icon
              name={voice === "off" ? "mic" : "pause"}
              className={`glyph size-4.5 ${voice === "listening" ? "animate-pulse" : ""}`}
            />
          </span>
          {t(voice === "off" ? "phone.capture.paused" : "phone.capture.listening")}
        </button>
      </div>
      <VoiceProblem />
      <div className="flex flex-col gap-2">
        <div className="flex gap-2">
          {pick(camera, t("phone.capture.camera"), "camera")}
          {pick(gallery, t("phone.capture.gallery"), "vault")}
        </div>
        <input ref={camera} type="file" accept="image/*" capture="environment" hidden onChange={onFiles} />
        <input ref={gallery} type="file" accept="image/*" multiple hidden onChange={onFiles} />
        {photos.length ? <ImageThumbs urls={photos.map(photo => photo.url)} onRemove={removePhoto} /> : null}
      </div>
      <div className="flex flex-col gap-2">
        <Label>{t("phone.capture.sendTo")}</Label>
        <div
          role="radiogroup"
          aria-label={t("phone.capture.sendTo")}
          className="grid grid-cols-2 gap-1 rounded-xl bg-well p-1"
        >
          {TARGETS.map(id => (
            <button
              key={id}
              role="radio"
              aria-checked={target === id}
              className={`h-10 rounded-lg text-sm font-semibold ${target === id ? "bg-raised shadow-sm" : "text-secondary"}`}
              onClick={() => setTarget(id)}
            >
              {t(`phone.capture.to.${id}` as never)}
            </button>
          ))}
        </div>
        <p className="text-xs text-secondary">{t(`phone.capture.how.${target}` as never)}</p>
      </div>
      {error ? <p className="phone-error">{error}</p> : null}
      <button
        className="inline-flex h-13 items-center justify-center gap-2 rounded-2xl bg-accent text-lg font-semibold text-on-accent disabled:opacity-40"
        disabled={busy || !canCapture(text, photos.length)}
        onClick={() => void sendCapture()}
      >
        {busy ? <span className="spinner" /> : null}
        {t(`phone.capture.go.${target}` as never)}
      </button>
      {/* the microphone is one or the other: the dictation ends before the recording starts */}
      <button
        className="h-11 rounded-xl text-sm font-semibold text-accent-text"
        disabled={busy}
        onClick={() => {
          hideCapture();
          void startRecording();
        }}
      >
        {t("phone.record.instead")}
      </button>
    </Sheet>
  );
}
