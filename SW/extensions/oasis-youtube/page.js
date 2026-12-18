// OASIS page control: injected into the active tab on request from the app (background.js), in
// the extension's isolated world. Lists the visible controls and acts on one by its id. Injected
// again on every request, so it sets itself up once per page.
(() => {
  if (self.__oasisPage)
    return;

  const MAX_ITEMS = 200;
  const MAX_NAME = 80;
  const MAX_JSON = 60000; // the app reads frames up to 64 KiB
  const SELECTOR = [
    "a[href]", "button", "input:not([type=hidden])", "select", "textarea", "summary",
    "[role=button]", "[role=link]", "[role=option]", "[role=menuitem]", "[role=menuitemcheckbox]",
    "[role=menuitemradio]", "[role=tab]", "[role=checkbox]", "[role=radio]", "[role=switch]",
    "[role=combobox]", "[role=textbox]", "[role=searchbox]", "[role=listitem][tabindex]",
    "[contenteditable=''], [contenteditable=true]", "[onclick]", "[tabindex]:not([tabindex='-1'])"
  ].join(",");

  // Ids live only here (not in the DOM), so a page cannot give its own element a listed id.
  let nextId = 1;
  const idOf = new WeakMap();
  const byId = new Map();

  function idFor(el) {
    let id = idOf.get(el);
    if (!id) {
      id = nextId++;
      idOf.set(el, id);
      byId.set(id, new WeakRef(el));
    }
    return id;
  }

  function clip(text) {
    const t = String(text || "").replace(/\s+/g, " ").trim();
    return t.length > MAX_NAME ? t.slice(0, MAX_NAME) : t;
  }

  // A field only the user fills in: its value is never read.
  function secretOf(el) {
    if (el.tagName !== "INPUT")
      return "";
    const type = (el.type || "").toLowerCase();
    const auto = (el.autocomplete || "").toLowerCase();
    const hint = `${el.name || ""} ${el.id || ""}`.toLowerCase();
    if (type === "password")
      return "password";
    if (auto.startsWith("cc-") || /card.?num|ccnum|cvv|cvc|security.?code/.test(hint))
      return "card";
    if (auto === "one-time-code" || /\botp\b|one.?time/.test(hint))
      return "code";
    return "";
  }

  function nameOf(el) {
    const aria = el.getAttribute("aria-label");
    if (aria && aria.trim())
      return clip(aria);
    const by = el.getAttribute("aria-labelledby");
    if (by) {
      const text = by.split(/\s+/).map((id) => document.getElementById(id)?.innerText || "").join(" ");
      if (text.trim())
        return clip(text);
    }
    const field = el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT";
    if (field && el.labels && el.labels[0] && el.labels[0].innerText.trim())
      return clip(el.labels[0].innerText);
    if (field && el.placeholder)
      return clip(el.placeholder);
    if (el.tagName === "INPUT" && /^(button|submit|reset)$/i.test(el.type) && el.value)
      return clip(el.value);
    const text = field ? "" : el.innerText;
    if (text && text.trim())
      return clip(text);
    const img = el.tagName === "IMG" ? el : el.querySelector("img[alt]");
    if (img && img.alt && img.alt.trim())
      return clip(img.alt);
    return clip(el.title || el.getAttribute("name") || "");
  }

  function valueOf(el, secret) {
    if (secret)
      return null;
    if (el.tagName === "SELECT")
      return clip(el.selectedOptions[0]?.text || "");
    if (el.tagName === "INPUT" || el.tagName === "TEXTAREA")
      return /^(checkbox|radio|button|submit|reset|image|file)$/i.test(el.type) ? null : clip(el.value);
    if (el.isContentEditable)
      return clip(el.innerText);
    return null;
  }

  function visible(el, r) {
    if (r.width < 2 || r.height < 2)
      return false;
    if (r.bottom <= 0 || r.right <= 0 || r.top >= innerHeight || r.left >= innerWidth)
      return false;
    const style = getComputedStyle(el);
    if (style.visibility === "hidden" || style.display === "none" || Number(style.opacity) === 0)
      return false;
    // Covered by something else (a dialog over the page, a sticky header): not listed.
    const x = Math.min(Math.max(r.left + r.width / 2, 0), innerWidth - 1);
    const y = Math.min(Math.max(r.top + r.height / 2, 0), innerHeight - 1);
    const hit = document.elementFromPoint(x, y);
    return !hit || el.contains(hit) || hit.contains(el) || (hit.tagName === "LABEL" && hit.control === el);
  }

  function list() {
    for (const [id, ref] of byId)
      if (!ref.deref()) byId.delete(id);

    const taken = new Map(); // element -> its name, to drop a control inside a same-named one
    const items = [];
    for (const el of document.querySelectorAll(SELECTOR)) {
      const r = el.getBoundingClientRect();
      if (!visible(el, r))
        continue;
      // A region that takes most of the page (a focusable list, a clickable wrapper) is no control.
      if (!/^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) && !el.isContentEditable
          && r.width * r.height > 0.5 * innerWidth * innerHeight)
        continue;
      const name = nameOf(el);
      const outer = el.parentElement && el.parentElement.closest(SELECTOR);
      if (outer && taken.has(outer) && taken.get(outer) === name)
        continue;
      taken.set(el, name);
      const secret = secretOf(el);
      const roleAttr = (el.getAttribute("role") || "").toLowerCase();
      items.push({
        id: idFor(el),
        tag: el.tagName.toLowerCase(),
        role: roleAttr || (el.isContentEditable && !/^(INPUT|TEXTAREA)$/.test(el.tagName) ? "textbox" : ""),
        type: el.tagName === "INPUT" ? (el.type || "text").toLowerCase() : "",
        name,
        value: valueOf(el, secret),
        disabled: !!(el.disabled || el.getAttribute("aria-disabled") === "true"),
        checked: !!(el.checked || ["aria-checked", "aria-selected", "aria-pressed"].some((a) => el.getAttribute(a) === "true")),
        focused: document.activeElement === el,
        secret,
        rect: [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)]
      });
    }
    // Reading order: rows top to bottom (8 px apart counts as one row), then left to right.
    items.sort((a, b) => (Math.round(a.rect[1] / 8) - Math.round(b.rect[1] / 8)) || (a.rect[0] - b.rect[0]));
    items.length = Math.min(items.length, MAX_ITEMS);
    while (items.length && JSON.stringify(items).length > MAX_JSON)
      items.length = Math.floor(items.length * 0.9);
    return { ok: true, items };
  }

  function find(id) {
    const el = byId.get(Number(id))?.deref();
    return el && el.isConnected ? el : null;
  }

  function click(el) {
    el.scrollIntoView({ block: "center", inline: "center" });
    const r = el.getBoundingClientRect();
    const at = { bubbles: true, cancelable: true, composed: true, view: window, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2, button: 0 };
    el.dispatchEvent(new PointerEvent("pointerover", at));
    el.dispatchEvent(new PointerEvent("pointerdown", { ...at, buttons: 1, pointerType: "mouse", isPrimary: true }));
    el.dispatchEvent(new MouseEvent("mousedown", { ...at, buttons: 1 }));
    if (typeof el.focus === "function")
      el.focus({ preventScroll: true });
    el.dispatchEvent(new PointerEvent("pointerup", { ...at, pointerType: "mouse", isPrimary: true }));
    el.dispatchEvent(new MouseEvent("mouseup", at));
    el.click();
  }

  // Set the text the way a person typing would leave it: the value through the element's own
  // setter, then input and change events (React and Vue read those).
  function setText(el, text, append) {
    if (secretOf(el))
      return { ok: false, error: "secret field" };
    el.scrollIntoView({ block: "center" });
    el.focus();
    if (el.tagName === "SELECT") {
      const want = text.trim().toLowerCase();
      const option = [...el.options].find((o) => o.text.trim().toLowerCase() === want)
        || [...el.options].find((o) => o.text.toLowerCase().includes(want));
      if (!option)
        return { ok: false, error: "no such option" };
      el.value = option.value;
      el.dispatchEvent(new Event("change", { bubbles: true }));
      return { ok: true };
    }
    if (el.tagName === "INPUT" || el.tagName === "TEXTAREA") {
      const proto = el.tagName === "INPUT" ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
      const setter = Object.getOwnPropertyDescriptor(proto, "value").set;
      const next = append ? el.value + text : text;
      if (!append)
        el.select();
      setter.call(el, next);
      el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertText", data: text }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
      return { ok: true };
    }
    if (el.isContentEditable) {
      if (!append)
        document.execCommand("selectAll");
      document.execCommand("insertText", false, text);
      return { ok: true };
    }
    return { ok: false, error: "not a text box" };
  }

  self.__oasisPage = (msg) => {
    try {
      const op = String(msg && msg.op || "");
      if (op === "list")
        return list();
      if (op === "scroll") {
        const top = (msg.direction === "up" ? -0.8 : 0.8) * innerHeight;
        const before = scrollY;
        window.scrollBy({ top, behavior: "instant" });
        if (scrollY === before) {
          // The page scrolls a box of its own, not the window: the one under the middle.
          let box = document.elementFromPoint(innerWidth / 2, innerHeight / 2);
          while (box && !(box.scrollHeight > box.clientHeight + 4 && /(auto|scroll)/.test(getComputedStyle(box).overflowY)))
            box = box.parentElement;
          if (box)
            box.scrollBy({ top, behavior: "instant" });
        }
        return { ok: true };
      }
      const el = find(msg.el);
      if (!el)
        return { ok: false, error: "gone" };
      if (op === "click") {
        click(el);
        return { ok: true };
      }
      if (op === "type")
        return setText(el, String(msg.text || ""), !!msg.append);
      return { ok: false, error: "unknown op" };
    } catch (e) {
      return { ok: false, error: String(e && e.message || e) };
    }
  };
})();
