/* Scripted OASIS demos on a Windows 11 desktop (hero + "what you can say"). Made-up data. DOM + CSS only. */
(function () {
  'use strict';
  var tpl = document.getElementById('desk-tpl');
  var reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
  var NOTE = 'Darshan, the meeting moves to Thursday at ten. Please bring the';

  // Same words as the app's live pill.
  var WORDS = {
    listening: ['Listening', 'Live mode is on'], hearing: ['Hearing you', 'Keep talking'], thinking: ['Thinking', ''],
    working: ['Working', 'One thing at a time'], asking: ['Send?', 'Say run or cancel'], done: ['Done', ''], stopped: ['Stopped', 'The line is clear']
  };

  // Scenes. [ms, {st: pill state, sm: small text, cls: screen classes, line: "2 in line", capt: caption, say: type-out ms,
  //   shift: pill to the right half, ptr: [selector, fx, fy] | null, press: 1, typ: [class, text, ms, max fraction], clr: class, txt: [class, text]}]
  function msg(text, said) {
    return { end: 17500, still: 9800, ev: [
      [0, { st: 'listening', cls: 's-bg s-hot-wa', ptr: null }], [600, { st: 'hearing', capt: said, say: 2000 }],
      [2900, { st: 'thinking' }],
      [3500, { st: 'working', sm: 'Opening WhatsApp', ptr: ['.k-tb-wa'] }],
      [4600, { cls: 's-bg s-chat', press: 1 }],
      [5600, { sm: 'Finding Dhanush', ptr: ['.k-row-dh'] }],
      [6600, { cls: 's-bg s-chat s-found', press: 1 }],
      [7600, { sm: 'Typing', ptr: ['.cfield', .15, .5], typ: ['k-msgbox', text, 1100], txt: ['k-sentt', text] }],
      [9800, { st: 'asking' }],
      [12200, { st: 'hearing', capt: 'Run.', say: 500 }],
      [13000, { st: 'working', sm: 'Sending', ptr: ['.k-sendwa'] }],
      [13900, { st: 'done', sm: 'Sent', cls: 's-bg s-chat s-found s-sent', press: 1, clr: 'k-msgbox' }],
      [15200, { st: 'listening', ptr: null }]] };
  }
  var S = {
    snap: { end: 9500, still: 7000, ev: [
      [0, { st: 'listening', cls: 's-bg s-hot-note', ptr: null }], [600, { st: 'hearing', capt: 'Open Notepad and put it on the left half.', say: 2200 }],
      [3000, { st: 'thinking' }],
      [3700, { st: 'working', sm: 'Opening Notepad', ptr: ['.k-tb-note'] }],
      [4800, { cls: 's-bg s-note', press: 1 }],
      [5600, { sm: 'Moving to the left half', ptr: ['.k-w-note .tt', .2, .5] }],
      [6200, { cls: 's-bg s-note s-left', capt: '', shift: 1 }],
      [7000, { st: 'listening', ptr: null }]] },
    message: msg("I'm late", "Message Dhanush saying I'm late."),
    messageMini: msg('On my way', 'Message Dhanush saying on my way.'),
    click: { end: 9000, still: 4600, ev: [
      [0, { st: 'listening', cls: 's-page', ptr: null }], [600, { st: 'hearing', capt: 'Click Send.', say: 900 }],
      [1900, { st: 'thinking' }],
      [2500, { st: 'working', sm: 'Finding Send', ptr: ['.k-sendbtn'] }],
      [3900, { sm: 'Pressing Send', cls: 's-page s-press', press: 1 }],
      [4600, { st: 'done', sm: 'Pressed Send', cls: 's-page s-done' }],
      [6600, { st: 'listening', ptr: null }]] },
    stop: { end: 10000, still: 5600, ev: [
      [0, { st: 'working', sm: 'Typing', line: '3 in line', cls: 's-bg s-note s-left', shift: 1, capt: 'Type the meeting update, then open Chrome, then open Gmail.', ptr: ['.k-note-body', .12, .15], typ: ['k-notetext', NOTE, 6500, .72] }],
      [4000, { st: 'hearing', line: '', capt: 'Stop.', say: 500 }],
      [5000, { st: 'stopped', ptr: null }],
      [7400, { st: 'listening' }]] },
    spotify: { end: 7500, still: 5000, ev: [
      [0, { st: 'listening', cls: 's-hot-music', ptr: null }], [500, { st: 'hearing' }], [1900, { st: 'thinking' }],
      [2500, { st: 'working', sm: 'Opening Spotify', ptr: ['.k-tb-music'] }],
      [3600, { st: 'done', sm: 'Opened', cls: 's-music', press: 1 }],
      [5000, { st: 'listening', ptr: null }]] },
    move2: { end: 8500, still: 6500, ev: [
      [0, { st: 'listening', cls: 's-page s-mon2', ptr: null }], [500, { st: 'hearing' }], [3400, { st: 'thinking' }],
      [4000, { st: 'working', sm: 'Moving Chrome' }],
      [4300, { cls: 's-page s-mon2 s-tomon2' }],
      [6500, { st: 'listening' }]] },
    email: { end: 16000, still: 10000, ev: [
      [0, { st: 'listening', cls: 's-bg s-hot-mail', ptr: null }], [500, { st: 'hearing' }], [3300, { st: 'thinking' }],
      [3900, { st: 'working', sm: 'Opening Mail', ptr: ['.k-tb-mail'] }],
      [5000, { cls: 's-bg s-mail', press: 1 }],
      [5800, { sm: 'Filling in the email', ptr: ['.k-mto', .1, .5], typ: ['k-mto', 'Kaver', 700] }],
      [6800, { typ: ['k-msub', 'Invoice', 700], ptr: ['.k-msub', .1, .5] }],
      [7800, { typ: ['k-mbody', 'It is attached.', 1200], ptr: ['.k-mbody', .1, .3] }],
      [10000, { st: 'asking', ptr: null }],
      [12200, { st: 'hearing', say: 500 }],
      [13000, { st: 'working', sm: 'Sending', ptr: ['.k-msend'] }],
      [13900, { st: 'done', sm: 'Sent', cls: 's-bg s-mail s-done', press: 1 }],
      [15200, { st: 'listening', ptr: null }]] },
    talk: { end: 6500, still: 4400, ev: [
      [0, { st: 'listening', cls: 's-bg s-note', ptr: null }],
      [500, { st: 'hearing', typ: ['k-notetext', 'Thursday at ten works for me.', 3200] }],
      [4400, { st: 'listening' }]] },
    hello: { end: 8500, still: 7200, ev: [
      [0, { st: 'listening', cls: 's-bg s-hot-note', ptr: null }], [500, { st: 'hearing' }], [2900, { st: 'thinking' }],
      [3500, { st: 'working', sm: 'Opening Notepad', ptr: ['.k-tb-note'] }],
      [4500, { cls: 's-bg s-note', press: 1 }],
      [5500, { sm: 'Typing', ptr: ['.k-note-body', .1, .15], typ: ['k-notetext', 'hello', 800] }],
      [7200, { st: 'listening', ptr: null }]] }
  };
  S.stopMini = S.stop;

  function Desk(box, o) {
    box.appendChild(tpl.content.cloneNode(true));
    window.ofFill(box);
    var screen = box.querySelector('.screen'), pill = box.querySelector('.pill'), live = pill.parentNode;
    var face = box.querySelector('.face'), word = box.querySelector('.word'), lineEl = box.querySelector('.line');
    var ptr = box.querySelector('.ptr'), caption = o.caption || null;
    var scene = null, t = 0, next = 0, typers = {}, paused = false, seen = false, ptrOn = false, done = false;
    var q = function (c) { return box.querySelector('.' + c); };

    function scale() { screen.style.setProperty('--k', box.clientWidth / 960); }
    scale();
    if ('ResizeObserver' in window) new ResizeObserver(scale).observe(box); else addEventListener('resize', scale);

    function setState(s, small) {
      pill.dataset.state = s; window.ofSet(face, s);
      var w = WORDS[s];
      word.textContent = w[0];
      if (s === 'thinking') { var d = document.createElement('span'); d.className = 'dots'; d.innerHTML = '<i></i><i></i><i></i>'; word.appendChild(d); }
      var txt = small || w[1];
      if (txt) { var sm = document.createElement('small'); sm.textContent = txt; word.appendChild(sm); }
    }
    // Centre of an element in screen coordinates; offsetLeft ignores window transforms.
    function pos(sel, fx, fy) {
      var el = screen.querySelector(sel), x = 0, y = 0, w = el.offsetWidth, h = el.offsetHeight;
      for (var e = el; e && e !== screen; e = e.offsetParent) { x += e.offsetLeft; y += e.offsetTop; }
      return [x + w * (fx == null ? .5 : fx), y + h * (fy == null ? .5 : fy)];
    }
    function move(p) {
      if (!p) { ptr.classList.remove('on'); ptrOn = false; return; }
      var xy = pos(p[0], p[1], p[2]);
      if (!ptrOn) { // appear from the right, then glide
        ptr.classList.add('jump'); ptr.style.transform = 'translate(780px,300px)'; void ptr.offsetWidth; ptr.classList.remove('jump');
        ptr.classList.add('on'); ptrOn = true;
      }
      ptr.style.transform = 'translate(' + Math.round(xy[0]) + 'px,' + Math.round(xy[1]) + 'px)';
    }
    function press() { ptr.classList.remove('press'); void ptr.offsetWidth; ptr.classList.add('press'); }
    function typeNow(ty, ms) {
      var f = Math.min(ty.max, Math.max(0, (ms - ty.t0) / ty.dur));
      ty.el.textContent = ty.text.slice(0, Math.round(ty.text.length * f));
    }
    function fire(e, instant) {
      if (e.st) setState(e.st, e.sm);
      else if (e.sm) setState(pill.dataset.state, e.sm);
      if (e.cls !== undefined) screen.className = 'screen ' + e.cls;
      if (e.line !== undefined) lineEl.textContent = e.line;
      if (e.shift !== undefined) live.classList.toggle('aside', !!e.shift);
      if (e.capt !== undefined && caption) {
        delete typers.cap; caption.textContent = '';
        if (e.say && !instant) typers.cap = { el: caption, text: e.capt, t0: t, dur: e.say, max: 1 }; else caption.textContent = e.capt;
      }
      if ('ptr' in e) move(e.ptr);
      if (e.press && !instant) press();
      if (e.txt) q(e.txt[0]).textContent = e.txt[1];
      if (e.clr) { delete typers[e.clr]; q(e.clr).textContent = ''; }
      if (e.typ) {
        var ty = { el: q(e.typ[0]), text: e.typ[1], t0: t, dur: e.typ[2], max: e.typ[3] || 1 };
        typers[e.typ[0]] = ty;
        if (instant) typeNow(ty, t + 1e9);
      }
    }
    function reset() {
      t = 0; next = 0; typers = {}; done = false;
      Array.prototype.forEach.call(box.querySelectorAll('[data-t]'), function (n) { n.textContent = ''; });
      Array.prototype.forEach.call(box.querySelectorAll('[data-d]'), function (n) { n.textContent = n.dataset.d; });
      if (caption) caption.textContent = '';
      lineEl.textContent = ''; live.classList.remove('aside');
      screen.className = 'screen'; ptr.classList.remove('on'); ptrOn = false;
      setState('listening');
    }
    function play(s) {
      scene = s; reset();
      while (next < s.ev.length && s.ev[next][0] <= 0) fire(s.ev[next++][1], reduced);
      if (reduced) { // one finished frame per scene
        s.ev.forEach(function (p) { if (p[0] <= s.still) { t = p[0]; fire(p[1], true); } });
        done = true;
      }
    }
    function running() { return !reduced && !paused && seen && !document.hidden && scene && !done; }
    function tick() {
      if (!running()) return;
      t += 100;
      while (next < scene.ev.length && scene.ev[next][0] <= t) fire(scene.ev[next++][1], false);
      for (var id in typers) typeNow(typers[id], t);
      if (t >= scene.end) { done = true; if (o.onEnd) o.onEnd(); }
    }
    if ('IntersectionObserver' in window) new IntersectionObserver(function (en) { seen = en[0].isIntersecting; }, { threshold: 0.2 }).observe(box);
    if (!reduced) setInterval(tick, 100);
    return { play: play, setPaused: function (p) { paused = p; } };
  }

  // Hero demo
  var heroBox = document.getElementById('box');
  if (heroBox) {
    var order = ['snap', 'message', 'click', 'stop'], idx = 0;
    var tabs = Array.prototype.slice.call(document.querySelectorAll('#tabs .scene'));
    var pp = document.getElementById('pp');
    if (reduced) pp.hidden = true;
    var hero = Desk(heroBox, { caption: document.getElementById('caption'), onEnd: function () { go((idx + 1) % order.length); } });
    var go = function (i) {
      idx = i;
      tabs.forEach(function (b, j) { b.setAttribute('aria-pressed', String(j === i)); });
      hero.play(S[order[i]]);
    };
    tabs.forEach(function (b, i) { b.addEventListener('click', function () { go(i); }); });
    pp.addEventListener('click', function () {
      var p = pp.getAttribute('aria-pressed') !== 'true';
      hero.setPaused(p);
      pp.setAttribute('aria-pressed', String(p));
      pp.setAttribute('aria-label', p ? 'Play the demo' : 'Pause the demo');
    });
    go(0);
  }

  // "What you can say": pick a phrase, see its result on a small desktop.
  var ui = document.getElementById('say-ui');
  if (ui) {
    var mini = Desk(document.getElementById('mbox'), {});
    var cats = Array.prototype.slice.call(ui.querySelectorAll('.cat'));
    var groups = Array.prototype.slice.call(ui.querySelectorAll('.bubs'));
    var result = document.getElementById('say-result');
    var panel = document.getElementById('say-panel');
    var mcap = document.getElementById('mcap');
    var pick = function (b) {
      Array.prototype.forEach.call(ui.querySelectorAll('.sb'), function (x) { x.setAttribute('aria-pressed', String(x === b)); });
      result.textContent = b.dataset.res;
      mcap.textContent = b.textContent.replace(/^"|"$/g, '');
      mini.play(S[b.dataset.scene === 'message' ? 'messageMini' : b.dataset.scene]);
    };
    var cat = function (i, focus, quiet) {
      cats.forEach(function (c, j) { c.setAttribute('aria-selected', String(j === i)); c.tabIndex = j === i ? 0 : -1; });
      groups.forEach(function (g, j) { g.hidden = j !== i; });
      panel.setAttribute('aria-labelledby', 'cat-' + i);
      if (focus) cats[i].focus();
      if (!quiet) pick(groups[i].querySelector('.sb'));
    };
    cats.forEach(function (c, i) {
      c.addEventListener('click', function () { cat(i); });
      c.addEventListener('keydown', function (e) {
        var d = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
        if (d) { e.preventDefault(); cat((i + d + cats.length) % cats.length, true); }
      });
    });
    Array.prototype.forEach.call(ui.querySelectorAll('.sb'), function (b) { b.addEventListener('click', function () { pick(b); }); });
    // The first phrase is picked on arrival; its scene plays once the section is in view.
    pick(groups[0].querySelector('.sb'));
  }
})();
