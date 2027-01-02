import { MAX_SHARED_BYTES } from "../../domain/mobile/share";
import { readUrl } from "../../infrastructure/images";
import { captureUpload } from "../../infrastructure/mobile";
import { t } from "../../shared/i18n";
import { useDraftsStore } from "../conversations/drafts";
import { prepImages } from "../conversations/images";

/** Files picked in the phone's composer, into what waits in conversation `key`: a picture goes inline, any other file (and
 *  a picture that cannot be read) to the vault on the server, as its path there. Why files did not go, "" when all did. */
export async function attachPicked(key: string, files: File[]) {
  const problems: string[] = [];
  for (const file of files) {
    try {
      const [image] = await prepImages([file]);
      if (!image && file.size > MAX_SHARED_BYTES) throw t("phone.share.tooBig");
      const path = image ? "" : await captureUpload(file.name, (await readUrl(file)).split(",")[1] ?? "");
      useDraftsStore.setState(draft => {
        if (image) (draft.attached[key] ??= []).push(image);
        else (draft.files[key] ??= []).push(path);
      });
    } catch (error) {
      const why =
        typeof error === "string" ? error : error instanceof DOMException ? t("phone.share.unreadable") : String(error);
      problems.push(`${file.name}: ${why}`);
    }
  }
  return problems.join("\n");
}
