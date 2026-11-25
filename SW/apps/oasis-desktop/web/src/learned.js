// Plain-words view of one "What OASIS learned" entry (engine: LearnedEntry).
const WHERE = { Desktop: 'on the desktop', Chat: 'in chat apps', Mail: 'in mail', Editor: 'in editors', Browser: 'in the browser', Other: 'in other apps' };

/** @param {{ pattern: string, context: string, label: string, count: number }} e */
export function describeLearned(e) {
  return {
    where: /** @type {Record<string, string>} */ (WHERE)[e.context] ?? e.context,
    what: e.label === 'Command' ? 'Runs it' : 'Types it',
    times: `${e.count} time${e.count === 1 ? '' : 's'}`,
  };
}

/** The export button's text: shows how many examples are kept. */
export const exportLabel = (/** @type {number} */ n) => `Export examples (${n})`;

/** One "apps typed directly" row: the program name without ".exe", and how often it ignored a paste. */
export const describeDirect = (/** @type {[string, number]} */ [app, fails]) => ({
  name: app.replace(/\.exe$/i, ''),
  what: `Pastes were ignored ${fails} time${fails === 1 ? '' : 's'}`,
});
