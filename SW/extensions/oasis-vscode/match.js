// Finds the file or folder a spoken name means. No VS Code here, so it is tested on its own.

const squash = (s) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');

/** A rough sound key: vowels alike, doubles dropped ("OSS win" and "oasis-win" come close). */
function sound(s) {
  return squash(s).replace(/[aeiouy]+/g, 'a').replace(/[cq]/g, 'k').replace(/z/g, 's').replace(/w/g, 'v').replace(/(.)\1+/g, '$1');
}

function distance(a, b) {
  let row = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i++) {
    const next = [i];
    for (let j = 1; j <= b.length; j++) {
      next[j] = Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
    }
    row = next;
  }
  return row[b.length];
}

const alike = (a, b) => (a && b ? 1 - distance(a, b) / Math.max(a.length, b.length) : 0);

/** How well `said` names `name`, 0 to 1. */
function score(said, name) {
  const [a, b] = [squash(said), squash(name)];
  if (a === b) return 1;
  return Math.min(0.99, Math.max(alike(a, b), alike(sound(said), sound(name)) * 0.95));
}

const base = (path) => path.split('/').pop();

/**
 * The paths `said` may mean, best first. One: open it. Several: they are too close to tell apart,
 * so ask. None: nothing fits. Of paths with the same name the least deep comes first.
 */
function best(said, paths, least = 0.6, close = 0.06) {
  const scored = paths
    .map((path) => ({ path, score: score(said, base(path)) }))
    .filter((p) => p.score >= least)
    .sort((a, b) => b.score - a.score || a.path.split('/').length - b.path.split('/').length || a.path.localeCompare(b.path));
  return scored.filter((p) => p.score >= scored[0].score - (scored[0].score === 1 ? 0 : close)).map((p) => p.path);
}

/** Every folder that holds one of `files`, itself or deeper. */
function foldersOf(files) {
  const found = new Set();
  for (const file of files) {
    const parts = file.split('/');
    for (let n = parts.length - 1; n > 0; n--) found.add(parts.slice(0, n).join('/'));
  }
  return [...found];
}

/** Where `word` is in `text` the `nth` time, not caring about case; whole words before parts. -1: not there. */
function findWord(text, word, nth = 1) {
  const escaped = word.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/ /g, '[ _-]?');
  for (const pattern of [`(?<![\\p{L}\\p{N}_])${escaped}(?![\\p{L}\\p{N}_])`, escaped]) {
    const hits = [...text.matchAll(new RegExp(pattern, 'giu'))];
    if (hits.length >= nth) return { at: hits[nth - 1].index, length: hits[nth - 1][0].length };
  }
  return null;
}

/** `sound` for one word of code, with the letters nobody says left out: "right" is "write". */
const spoken = (s) => sound(squash(s).replace(/^wr/, 'r').replace(/^kn/, 'n').replace(/igh/g, 'i').replace(/(.{2})e$/, '$1'));

/**
 * What to look for in `text` when `said` was heard: as it is written there ("set text" is
 * `set_text`), else the word of the text that sounds most like it. Null: nothing comes close.
 */
function wordIn(text, said) {
  const hit = findWord(text, said);
  if (hit) return text.slice(hit.at, hit.at + hit.length);
  const want = spoken(said);
  if (want.length < 2) return null;
  let top = null;
  for (const word of new Set(text.match(/[\p{L}_][\p{L}\p{N}_]*/gu) || [])) {
    if (squash(word).length < 3) continue;
    const key = spoken(word);
    const fit = key === want ? 1 + alike(squash(said), squash(word)) : Math.min(alike(want, key), alike(squash(said), squash(word)));
    if (fit >= 0.75 && (!top || fit > top.fit)) top = { word, fit };
  }
  return top && top.word;
}

module.exports = { best, foldersOf, findWord, score, wordIn };
