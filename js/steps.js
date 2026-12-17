/* "Four steps": the face travels along the flow; each tile has its own small visual. */
(function () {
  'use strict';
  var flow = document.getElementById('flow');
  if (!flow) return;
  var reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
  var tiles = Array.prototype.slice.call(flow.querySelectorAll('.st'));
  var decide = document.getElementById('decide');
  var wave = document.getElementById('wave');
  var fface = flow.querySelector('.flow-face'), POSE = ['hearing', 'thinking', 'working', 'asking'];
  var cur = 0, hold = false, seen = false, resetT = 0, heldUntil = 0;

  window.ofSet(fface, POSE[0]);
  // Voice waveform: bars with their own peak and pace.
  for (var n = 0; n < 28; n++) {
    var b = document.createElement('i');
    b.style.setProperty('--h', (0.25 + 0.75 * Math.abs(Math.sin(n * 1.7) * Math.cos(n * 0.6))).toFixed(2));
    b.style.setProperty('--d', ((n * 83) % 700) + 'ms');
    wave.appendChild(b);
  }

  function select(i, byUser) {
    cur = i;
    tiles.forEach(function (t, j) {
      if (j === i) { t.dataset.on = 'true'; t.setAttribute('aria-current', 'step'); }
      else { t.removeAttribute('data-on'); t.removeAttribute('aria-current'); }
    });
    flow.style.setProperty('--i', i);
    window.ofSet(fface, POSE[i]);
    if (byUser) heldUntil = Date.now() + 12000;
  }
  tiles.forEach(function (t, i) {
    t.addEventListener('click', function () { select(i, true); });
    t.addEventListener('keydown', function (e) {
      if (e.target === t && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); select(i, true); }
    });
  });

  // The visitor answers "Send?" for real; it resets after a moment.
  function answer(r) {
    decide.dataset.res = r;
    heldUntil = Date.now() + 12000;
    clearTimeout(resetT);
    resetT = setTimeout(function () { delete decide.dataset.res; }, 2600);
  }
  decide.querySelector('.run').addEventListener('click', function () { answer('sent'); });
  decide.querySelector('.cancel').addEventListener('click', function () { answer('no'); });

  if (reduced) return;
  flow.addEventListener('pointerenter', function () { hold = true; });
  flow.addEventListener('pointerleave', function () { hold = flow.matches(':focus-within'); });
  flow.addEventListener('focusin', function () { hold = true; });
  flow.addEventListener('focusout', function () { hold = flow.matches(':hover'); });
  if ('IntersectionObserver' in window) new IntersectionObserver(function (en) { seen = en[0].isIntersecting; }, { threshold: 0.4 }).observe(flow);
  setInterval(function () {
    if (seen && !hold && !document.hidden && Date.now() > heldUntil) select((cur + 1) % tiles.length, false);
  }, 4500);
})();
