//! The web page in front, as the OASIS Bridge extension reads it (owner 2026-12-18: Goals on shops
//! such as Zepto, Uber and Amazon misread the browser's UI Automation list). Each control becomes
//! an [`Element`] with a UI Automation kind, so the goal planner's list, its payment hand-over and
//! its password check work the same on a page as in any window. Pure: the engine reads the JSON.

use crate::voice::planner::controls;
use crate::voice::screen::Element;

/// One control as the extension sends it (fields of an `items[]` entry of `page.reply`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageItem {
    /// The extension's id for the control on this page; actions name it.
    pub id: u64,
    /// Lower-case tag name: `a`, `button`, `input`, …
    pub tag: String,
    /// The ARIA role attribute, lower case; `textbox` for an editable area without one.
    pub role: String,
    /// An input's `type`, lower case.
    pub input_type: String,
    pub name: String,
    /// Never sent for a secret field.
    pub value: Option<String>,
    pub disabled: bool,
    /// Checked, selected or pressed.
    pub checked: bool,
    pub focused: bool,
    /// `password`, `card` or `code` for a field only the user fills in; empty otherwise.
    pub secret: String,
    /// CSS pixels in the tab's viewport: left, top, width, height.
    pub rect: (f64, f64, f64, f64),
}

/// A control of the page: the extension's id, and the control as the planner reads it. The
/// element's `rect` is in the page's CSS pixels, not the screen's: act on it only by `id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageEl {
    pub id: u64,
    pub element: Element,
}

/// The UI Automation kind a web control reads as, so the planner's checks hold (a pay button is a
/// `Button`, a text box an `Edit`).
fn kind(item: &PageItem) -> &'static str {
    match item.role.as_str() {
        "button" | "switch" => return "Button",
        "link" => return "Hyperlink",
        "option" | "listitem" | "gridcell" => return "ListItem",
        "menuitem" | "menuitemcheckbox" | "menuitemradio" => return "MenuItem",
        "tab" => return "TabItem",
        "checkbox" => return "CheckBox",
        "radio" => return "RadioButton",
        "combobox" | "listbox" => return "ComboBox",
        "textbox" | "searchbox" => return "Edit",
        "slider" => return "Slider",
        _ => {}
    }
    match (item.tag.as_str(), item.input_type.as_str()) {
        ("a", _) => "Hyperlink",
        ("select", _) => "ComboBox",
        ("textarea", _) => "Edit",
        ("input", "checkbox") => "CheckBox",
        ("input", "radio") => "RadioButton",
        ("input", "range") => "Slider",
        ("input", "button" | "submit" | "reset" | "image") => "Button",
        ("input", _) => "Edit",
        _ => "Button",
    }
}

/// The control as the planner reads it. A secret field's name says what it is, so the planner's
/// `secret_field` refuses to type into it whatever the page calls it.
pub fn page_el(item: &PageItem) -> PageEl {
    let mut name = item.name.split_whitespace().collect::<Vec<_>>().join(" ");
    let secret = match item.secret.as_str() {
        "password" => Some("password"),
        "card" => Some("card number"),
        "code" => Some("one-time code"),
        _ => None,
    };
    if let Some(s) = secret {
        name = if name.is_empty() { s.to_string() } else { format!("{name} ({s})") };
    }
    if item.disabled {
        name.push_str(" (disabled)");
    }
    let (x, y, w, h) = item.rect;
    let element = Element {
        name,
        role: kind(item).to_string(),
        rect: (x as i32, y as i32, (x + w) as i32, (y + h) as i32),
        focused: item.focused,
        selected: item.checked,
        value: item.value.clone().filter(|_| secret.is_none()),
        held: None,
    };
    PageEl { id: item.id, element }
}

/// The numbered list ("#4 Button "Add""), as [`controls`] writes it, and the control behind each
/// number in order.
pub fn page_list(items: &[PageItem]) -> (String, Vec<PageEl>) {
    let els: Vec<PageEl> = items.iter().map(page_el).collect();
    let elements: Vec<Element> = els.iter().map(|e| e.element.clone()).collect();
    let (text, picked) = controls(&elements);
    (text, picked.into_iter().map(|i| els[i].clone()).collect())
}

/// Whether the window in front shows this tab: browsers title it "<tab title> - Google Chrome".
pub fn same_tab(window_title: &str, tab_title: &str) -> bool {
    let tab = tab_title.trim();
    !tab.is_empty() && window_title.contains(tab)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64, tag: &str, role: &str, name: &str) -> PageItem {
        PageItem { id, tag: tag.into(), role: role.into(), name: name.into(), rect: (10.0, 20.0, 80.0, 30.0), ..Default::default() }
    }

    #[test]
    fn web_controls_read_as_window_controls() {
        let cases = [
            (item(1, "button", "", "Add"), "Button"),
            (item(2, "a", "", "Cart"), "Hyperlink"),
            (item(3, "div", "button", "ADD"), "Button"),
            (item(4, "div", "option", "Milk"), "ListItem"),
            (item(5, "select", "", "Size"), "ComboBox"),
            (item(6, "div", "textbox", "Message"), "Edit"),
            (PageItem { input_type: "search".into(), ..item(7, "input", "", "Search") }, "Edit"),
            (PageItem { input_type: "checkbox".into(), ..item(8, "input", "", "Gift") }, "CheckBox"),
            (PageItem { input_type: "submit".into(), ..item(9, "input", "", "Go") }, "Button"),
            (item(10, "input", "combobox", "Where to?"), "ComboBox"),
            (item(11, "span", "", "Clickable"), "Button"),
        ];
        for (i, want) in cases {
            assert_eq!(page_el(&i).element.role, want, "{i:?}");
        }
    }

    #[test]
    fn the_list_has_the_planner_s_numbers_values_and_marks() {
        let items = vec![
            PageItem { input_type: "search".into(), value: Some("milk".into()), focused: true, ..item(41, "input", "", "Search for products") },
            item(42, "button", "", "  Add\n to cart "),
            PageItem { rect: (0.0, 0.0, 0.0, 0.0), ..item(43, "button", "", "Hidden") },
            PageItem { checked: true, ..item(44, "div", "tab", "Fruits") },
            PageItem { disabled: true, ..item(45, "button", "", "Checkout") },
        ];
        let (text, els) = page_list(&items);
        assert_eq!(
            text,
            "#1 Edit \"Search for products\" = \"milk\" [focused]\n#2 Button \"Add to cart\"\n#3 TabItem \"Fruits\" [selected]\n#4 Button \"Checkout (disabled)\""
        );
        assert_eq!(els.iter().map(|e| e.id).collect::<Vec<_>>(), [41, 42, 44, 45], "a control with no size is left out");
        assert_eq!(els[0].element.rect, (10, 20, 90, 50));
    }

    #[test]
    fn a_secret_field_names_itself_and_never_carries_its_value() {
        use crate::voice::planner::secret_field;
        for (secret, name) in [("password", "Enter PIN"), ("card", ""), ("code", "Code")] {
            let e = page_el(&PageItem { secret: secret.into(), value: Some("1234".into()), input_type: "text".into(), ..item(1, "input", "", name) }).element;
            assert!(secret_field(&e.name), "{secret}: {}", e.name);
            assert_eq!(e.value, None);
        }
        assert!(!secret_field(&page_el(&item(2, "input", "", "Search")).element.name));
    }

    #[test]
    fn a_pay_button_on_a_page_still_hands_over() {
        use crate::voice::planner::hands_over;
        let e = page_el(&item(9, "div", "button", "Place Order")).element;
        assert_eq!(e.role, "Button");
        assert!(hands_over(&e.name));
    }

    #[test]
    fn the_tab_must_be_the_window_in_front() {
        assert!(same_tab("Zepto - Google Chrome", "Zepto"));
        assert!(same_tab("Amazon.in : milk - Personal - Microsoft\u{200b} Edge", "Amazon.in : milk"));
        assert!(!same_tab("Untitled - Notepad", "Zepto"));
        assert!(!same_tab("Zepto - Google Chrome", "  "));
    }
}
