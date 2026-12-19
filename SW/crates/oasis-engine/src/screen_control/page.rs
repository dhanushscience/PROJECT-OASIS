//! Goals on a web page through the OASIS Bridge extension (owner 2026-12-18: on Zepto, Uber and
//! Amazon the browser's UI Automation list missed names and shifted numbers). When the window in
//! front is a browser tab the extension can read, the planner gets the page's own controls and
//! presses or types into them by the extension's ids; otherwise, or on any failure or a reply later
//! than [`TIMEOUT`], it reads the window through UI Automation as before. Pure part:
//! [`oasis_core::bridge::page`].

use std::sync::Mutex;
use std::time::Duration;

use oasis_core::bridge::page::{page_list, same_tab, PageEl, PageItem};
use oasis_core::voice::screen::Element;
use serde_json::{json, Value};

use super::lock;

const TIMEOUT: Duration = Duration::from_millis(1500);

/// The extension's ids of the newest list, by number; `None` when that list came from UI Automation.
static LISTED: Mutex<Option<Vec<u64>>> = Mutex::new(None);

fn ask(op: &str, more: Value) -> Option<Value> {
    let mut message = json!({"type": "oasis.page", "op": op});
    if let (Some(m), Some(more)) = (message.as_object_mut(), more.as_object()) {
        m.extend(more.clone());
    }
    oasis_platform::browser_bridge::page_request(message, TIMEOUT)
}

/// The tab's title and its controls from a `page.reply` to `list`.
fn parse(reply: &Value) -> Option<(String, Vec<PageItem>)> {
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let items = reply["items"].as_array()?.iter().filter_map(|i| {
        let r = i["rect"].as_array().filter(|r| r.len() == 4)?;
        let n = |k: usize| r[k].as_f64().unwrap_or(0.0);
        Some(PageItem {
            id: i["id"].as_u64()?,
            tag: text(i, "tag"),
            role: text(i, "role"),
            input_type: text(i, "type"),
            name: text(i, "name"),
            value: i["value"].as_str().map(str::to_string),
            disabled: i["disabled"] == true,
            checked: i["checked"] == true,
            focused: i["focused"] == true,
            secret: text(i, "secret"),
            rect: (n(0), n(1), n(2), n(3)),
        })
    });
    Some((text(reply, "title"), items.collect()))
}

/// The page in front as the numbered list, and the control behind each number; `None` when the
/// window titled `window_title` is not a tab the extension reads, or the page shows no control.
pub fn page_controls(window_title: &str) -> Option<(String, Vec<PageEl>)> {
    let (title, items) = parse(&ask("list", json!({}))?)?;
    if !same_tab(window_title, &title) {
        return None;
    }
    let (text, els) = page_list(&items);
    (!els.is_empty()).then_some((text, els))
}

/// For the planner's screen: the window's title line and the page's list, its controls as the
/// planner's elements; remembers their ids for [`page_act`]. `None` (and forgets them): read the
/// window through UI Automation.
pub fn screen(window_title: &str) -> Option<(String, Vec<Element>)> {
    let got = page_controls(window_title);
    *lock(&LISTED) = got.as_ref().map(|(_, els)| els.iter().map(|e| e.id).collect());
    let (text, els) = got?;
    Some((format!("Window: {window_title}\nPage controls (from the browser):\n{text}"), els.into_iter().map(|e| e.element).collect()))
}

/// The newest list came from the browser page (not UI Automation).
pub fn from_page() -> bool {
    lock(&LISTED).is_some()
}

/// What to do to a page control.
pub enum PageOp<'a> {
    Click,
    Type { text: &'a str, append: bool },
}

/// Act on control number `n` (from 1) of the newest list: `None` when that list came from UI
/// Automation (act there), else whether the extension did it. Never falls back to a click by
/// position: a page control's rect is in the page's pixels, not the screen's.
pub fn page_act(n: usize, op: PageOp) -> Option<Result<(), String>> {
    let id = lock(&LISTED).as_ref().map(|ids| ids.get(n.wrapping_sub(1)).copied())?;
    let Some(id) = id else { return Some(Err("no control with that number in the newest list".into())) };
    let reply = match op {
        PageOp::Click => ask("click", json!({"el": id})),
        PageOp::Type { text, append } => ask("type", json!({"el": id, "text": text, "append": append})),
    };
    Some(reply.map(|_| ()).ok_or_else(|| "the page did not take it (it may have changed): read the new list".into()))
}

/// The planner's press on a page control: `None` when the list came from UI Automation.
pub fn press(n: usize) -> Option<Result<&'static str, String>> {
    Some(page_act(n, PageOp::Click)?.map(|()| "page"))
}

/// The planner's type_text on page control `n` (the one named, or the focused one): the text set
/// through the page, then a real Enter when asked (the box has the focus; a made-up Enter would not
/// send a form). `None` when the list came from UI Automation or no control is meant.
pub fn type_text(n: Option<usize>, text: &str, append: bool, enter: bool) -> Option<String> {
    Some(match page_act(n?, PageOp::Type { text, append })? {
        Ok(()) => {
            if enter {
                let _ = super::tap(0x0D, false);
            }
            "Typed.".into()
        }
        Err(e) => format!("Error: could not type: {e}"),
    })
}

/// Scroll the page when the newest list came from it (a text box with the focus would swallow
/// PageDown); `false`: scroll another way.
pub fn scroll(up: bool) -> bool {
    lock(&LISTED).is_some() && ask("scroll", json!({"direction": if up { "up" } else { "down" }})).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_reply_becomes_items() {
        let reply = json!({"type": "page.reply", "id": 3, "ok": true, "title": "Zepto", "items": [
            {"id": 7, "tag": "input", "role": "", "type": "search", "name": "Search", "value": "milk", "disabled": false, "checked": false, "focused": true, "secret": "", "rect": [10, 20, 300, 40]},
            {"id": 8, "tag": "input", "type": "password", "name": "PIN", "value": null, "secret": "password", "rect": [0, 0, 10, 10]},
            {"id": "x", "rect": [0, 0, 1, 1]},
            {"id": 9, "rect": [0, 0]}
        ]});
        let (title, items) = parse(&reply).expect("parsed");
        assert_eq!(title, "Zepto");
        assert_eq!(items.len(), 2, "an item without a number id or a whole rect is dropped");
        assert_eq!((items[0].id, items[0].input_type.as_str(), items[0].value.as_deref(), items[0].focused), (7, "search", Some("milk"), true));
        assert_eq!(items[0].rect, (10.0, 20.0, 300.0, 40.0));
        assert_eq!((items[1].secret.as_str(), items[1].value.as_deref()), ("password", None));
        assert!(parse(&json!({"ok": true})).is_none());
    }

    #[test]
    fn without_a_page_list_the_planner_acts_through_ui_automation() {
        *lock(&LISTED) = None;
        assert!(press(1).is_none());
        assert!(type_text(Some(1), "x", false, false).is_none());
        assert!(!scroll(false));
        *lock(&LISTED) = Some(vec![41]);
        assert!(matches!(press(2), Some(Err(_))), "a number past the list");
        assert!(type_text(None, "x", false, false).is_none(), "no control meant: typed where the focus is");
        *lock(&LISTED) = None;
    }
}
