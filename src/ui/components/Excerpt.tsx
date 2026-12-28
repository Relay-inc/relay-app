/** A line a search found, with the words it found marked. */
export function Excerpt({ before, hit, after }: { before: string; hit: string; after: string }) {
  return (
    <>
      {before}
      <mark className="bg-mark text-label rounded-xs">{hit}</mark>
      {after}
    </>
  );
}
