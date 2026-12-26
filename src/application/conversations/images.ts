import type { Img, Item } from "../../domain/conversations/types";
import { IMG_OK } from "../../domain/conversations/events";
import { blobUrl, prepareImage, releaseUrl } from "../../infrastructure/images";

// Images shown through blob URLs: short strings, so redrawing the log does not re-parse megabytes of base64.
const toImg = (mediaType: string, data: string): Img => ({ mt: mediaType, data, url: blobUrl(mediaType, data) });
export const imageUrl = blobUrl;

/** Pasted or dropped files as images ready to send; what is not a readable image is left out. */
export const prepImages = async (files: File[]) =>
  (
    await Promise.all(
      files
        .filter(file => file.type.startsWith("image/"))
        .map(file =>
          prepareImage(file, IMG_OK)
            .then(image => image && toImg(image.mt, image.data))
            .catch(() => null),
        ),
    )
  ).filter((image): image is Img => !!image);
/** The pictures of `before` that `after` no longer shows: their blob urls freed. */
export function releaseReplaced(before: Item[], after: Item[]) {
  const shown = new Set(after.flatMap(item => item.imgs ?? []));
  for (const url of before.flatMap(item => item.imgs ?? [])) if (url && !shown.has(url)) releaseUrl(url);
}
/** Images that will not be sent: their blob urls freed. */
export const releaseImages = (images: Img[]) => images.forEach(image => releaseUrl(image.url));
