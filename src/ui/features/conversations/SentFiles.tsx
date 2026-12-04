import { useEffect, useState } from "react";
import { fileName } from "../../../domain/conversations/files";
import { openAttached, pictureUrl, releaseUrl } from "../../../application/conversations/attachments";
import { FileChips } from "../../components/FileChips";

const PICTURE = /\.(png|jpe?g|gif|webp)$/i;

// a picture read from its path; while it loads, or when it cannot be read, the file chip stands in
function Thumb({ path }: { path: string }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let made = "";
    let gone = false;
    pictureUrl(path)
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
  }, [path]);
  if (!url) return <FileChips paths={[path]} />;
  return (
    <button
      className="block flex-none p-0 border-0 bg-transparent cursor-default"
      title={fileName(path)}
      onClick={e => openAttached(path, e.altKey)}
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
 *  as a chip. A click opens the file where it is, Option-click shows it in Finder. */
export function SentFiles({ files, caption }: { files: string[]; caption?: string }) {
  const pictures = files.filter(path => PICTURE.test(path));
  const others = files.filter(path => !PICTURE.test(path));
  return (
    <div className="flex flex-col gap-2 items-start">
      {pictures.length ? (
        <div className="flex flex-wrap gap-2">
          {pictures.map(path => (
            <Thumb key={path} path={path} />
          ))}
        </div>
      ) : null}
      {others.length ? <FileChips paths={others} /> : null}
      {caption ? <div className="text-[13px] text-secondary">{caption}</div> : null}
    </div>
  );
}
