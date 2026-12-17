/* OASIS site: version line, SmartScreen link, optional 3D pad. */
(function () {
  'use strict';

  // The OASIS face (one pose per state, from the app). Every [data-of] slot gets the same markup.
  var OF = '<svg class="of" viewBox="0 0 40 40" data-s="listening" aria-hidden="true"><circle class="of-disc" cx="20" cy="20" r="19"/><circle class="of-edge" cx="20" cy="20" r="19"/><circle class="of-ring" cx="20" cy="20" r="21.5"/><circle class="of-arc" cx="20" cy="20" r="21.5" pathLength="100"/><g class="of-head"><g class="of-eyes"><ellipse class="of-eye l"/><ellipse class="of-eye r"/><path class="of-hap" d="M11.5 22.5Q14.5 17.5 17.5 22.5M22.5 22.5Q25.5 17.5 28.5 22.5"/></g></g><g class="of-dots"><circle cx="32.5" cy="3.5" r="1.2"/><circle cx="35.5" cy="1" r="1.2"/><circle cx="38.5" cy="-1.5" r="1.2"/></g></svg>';
  window.ofFill = function (root) {
    Array.prototype.forEach.call(root.querySelectorAll('[data-of]'), function (el) {
      el.innerHTML = OF;
      el.firstChild.dataset.s = el.dataset.of;
    });
  };
  window.ofSet = function (el, s) { el.dataset.of = s; var f = el.firstChild; if (f && f.dataset) f.dataset.s = s; };
  window.ofFill(document);

  // Newest release next to the download button; the static text stays if the API is unreachable.
  fetch('https://api.github.com/repos/dhanushscience/PROJECT-OASIS/releases/latest')
    .then(function (r) { return r.ok ? r.json() : null; })
    .then(function (d) {
      var m = document.getElementById('hero-meta');
      if (d && d.tag_name && m) m.textContent = d.tag_name + ' · Free beta · 11 MB installer';
    })
    .catch(function () {});

  // "Windows may warn you" opens its FAQ answer.
  function openHash() {
    var el = location.hash && document.querySelector(location.hash);
    if (el && el.tagName === 'DETAILS') el.open = true;
  }
  addEventListener('hashchange', openHash);
  openHash();

  // "What leaves your PC": the opt-ins cross the boundary only when switched on.
  Array.prototype.forEach.call(document.querySelectorAll('.sw'), function (s) {
    s.addEventListener('click', function () {
      var on = s.getAttribute('aria-checked') !== 'true';
      s.setAttribute('aria-checked', String(on));
      if (on) s.parentNode.dataset.on = 'true'; else delete s.parentNode.dataset.on;
    });
  });

  // 3D pad: three.js loads only when the visitor asks for it.
  var btn = document.getElementById('pad-3d');
  var canvas = document.getElementById('pad-canvas');
  var img = document.querySelector('#pad-stage img');
  var viewer = null, on = false;
  if (btn) btn.addEventListener('click', function () {
    on = !on;
    btn.setAttribute('aria-pressed', String(on));
    btn.textContent = on ? 'Back to photo' : 'View in 3D';
    canvas.hidden = !on;
    img.hidden = on;
    if (!on) { if (viewer) viewer.pause(); return; }
    if (viewer) { viewer.resume(); return; }
    btn.disabled = true;
    import('./viewer.js').then(function (m) { viewer = m.mount(canvas); })
      .catch(function () { on = false; canvas.hidden = true; img.hidden = false; btn.textContent = 'View in 3D'; })
      .finally(function () { btn.disabled = false; });
  });
})();
