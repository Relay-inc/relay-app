/** Runs tasks `max` at a time. The last one asked for goes first: a conversation opens at its end. One that is `gone`
 *  when its turn comes is not run, its promise rejects. */
export function fewAtOnce(max: number) {
  let running = 0;
  const waiting: (() => void)[] = [];
  return async <T>(task: () => Promise<T>, gone = () => false): Promise<T> => {
    // one that waited takes over the place of the one that ended
    if (running < max) running++;
    else await new Promise<void>(go => waiting.push(go));
    try {
      if (gone()) throw new Error("gone");
      return await task();
    } finally {
      const next = waiting.pop();
      if (next) next();
      else running--;
    }
  };
}
