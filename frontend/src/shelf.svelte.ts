// The library as last heard, shared by the pages that show it.

import {
  library,
  type Reply,
  type Shelved,
  type Standing,
} from "./api/library";

export const shelf = $state<{ titles: Shelved[] | null }>({ titles: null });

/** Takes a reply's titles; anything else is handed back to be said. */
export function take(reply: Reply): Reply {
  if (reply.kind === "ok") shelf.titles = reply.titles;
  return reply;
}

export const refresh = async () => take(await library());

export const entryFor = (kind: string, id: number) =>
  shelf.titles?.find((title) => title.kind === kind && title.id === id);

const done = (state: Standing | undefined) =>
  state === "have" || state === "downloaded";

/** One film, season or episode; a whole season covers its episodes. */
export function unitFor(
  entry: Shelved | undefined,
  season: number | null,
  episode: number | null,
) {
  const at = (number: number | null) =>
    entry?.units.find(
      (unit) => unit.season === season && unit.episode === number,
    );
  const own = at(episode);
  const whole = episode === null ? undefined : at(null);
  return whole && (done(whole.state) || !own) ? whole : own;
}
