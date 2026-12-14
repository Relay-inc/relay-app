import { useEffect, useState } from "react";
import { fileName } from "../../../domain/conversations/files";
import { openAttached, pictureUrl, releaseUrl } from "../../../application/conversations/attachments";
import { useNavigationStore } from "../../../application/navigation/store";
import { FileChips } from "../../components/FileChips";

export const PICTURE = /\.(png|jpe?g|gif|webp)$/i;

/** A picture of a conversation, fetched from the agent's machine, as a blob url: null while it loads or when it cannot
 *  be read. */
export function usePicture(path: string, chat: string) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let made = "";
    let gone = false;
    pictureUrl(path, chat)
      .then(loaded => {
        if (gone) return releaseUrl(loaded);
        made = loaded;
        setUrl(made);
      })
      .catch(() => {});
    return () => {
      gone = true;
      if (made) releaseUrl(made);
    };
  }, [path, chat]);
  return url;
}

// a picture as a thumbnail; while it loads, or when it cannot be read, the file chip stands in
function Thumb({ path, chat }: { path: string; chat: string }) {
  const url = usePicture(path, chat);
  if (!url) return <FileChips paths={[path]} chat={chat} />;
  return (
    <button
      className="block flex-none p-0 border-0 bg-transparent cursor-default"
      title={fileName(path)}
      onClick={e => openAttached(path, e.altKey, chat)}
    >
      <img
        className="block h-40 max-w-80 object-cover rounded-lg ring-1 ring-separator"
        src={url}
        alt={fileName(path)}
      />
    </button>
  );
}

/** The files Claude handed to the user (SendUserFile), where the call stood: a picture as a thumbnail, any other file
 *  as a chip. A click opens the file (fetched from the agent's machine), Option-click shows it in Finder. */
export function SentFiles({ files, caption }: { files: string[]; caption?: string }) {
  const chat = useNavigationStore(s => s.selected);
  const pictures = files.filter(path => PICTURE.test(path));
  const others = files.filter(path => !PICTURE.test(path));
  return (
    <div className="flex flex-col gap-2 items-start">
      {pictures.length ? (
        <div className="flex flex-wrap gap-2">
          {pictures.map(path => (
            <Thumb key={path} path={path} chat={chat} />
          ))}
        </div>
      ) : null}
      {others.length ? <FileChips paths={others} chat={chat} /> : null}
      {caption ? <div className="text-[13px] text-secondary">{caption}</div> : null}
    </div>
  );
}
