import { zoom } from "../../application/navigation/navigation";
import { useNavigationStore } from "../../application/navigation/store";

/** The image `zoom` shows large, over the whole window; a click closes it. */
export function ImageZoom() {
  const url = useNavigationStore(s => s.zoom);
  if (!url) return null;
  return (
    <div
      className="fixed inset-0 z-30 flex overflow-auto p-3 sm:p-10 bg-black/55 cursor-zoom-out"
      onClick={() => zoom("")}
    >
      {/* m-auto centres a short image and lets a tall one start at the top and scroll */}
      <img className="m-auto max-w-full rounded-lg shadow-2xl bg-bg" alt="" src={url} />
    </div>
  );
}
