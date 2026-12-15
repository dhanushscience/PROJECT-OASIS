//! Reading what has the keyboard focus inside a program's accessibility tree, for panel
//! detection. Ports of `Services/Context/UiFocusProbe.cs` (the focus and its ancestors) and the
//! tree scan of `WorkbenchRegionProbe.cs`. Which panel that means is decided in
//! `oasis_core::matching::panel`; this only reads.
//!
//! Electron IDEs build their accessibility tree lazily and deeply, so every walk has a deadline
//! and a size cap: a slow window gives a partial answer, never a stuck pad.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationElement, TreeScope_Children, UIA_CONTROLTYPE_ID,
};

use crate::window::{window_process_id, WindowId};

/// One control: `depth` 0 is the focus, 1 its parent, and so on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawNode {
    pub depth: usize,
    pub name: String,
    /// `ControlType.Edit`, `ControlType.Pane`, …
    pub control_type: String,
    pub automation_id: String,
    pub class_name: String,
}

/// A control met while scanning a whole window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawScanNode {
    pub depth: usize,
    pub name: String,
    pub class_name: String,
    pub automation_id: String,
    pub focus_within: bool,
}

const MAX_ANCESTORS: usize = 16;
const MAX_MEMBERSHIP_DEPTH: usize = 40;
const SIGNATURE_DEPTH: usize = 14;
const MAX_SCAN_NODES: usize = 4000;
/// A walk gives up after this long and returns what it has.
const WALK_BUDGET: Duration = Duration::from_millis(1200);

/// The programmatic name of a control-type id.
pub fn control_type_name(id: i32) -> &'static str {
    const NAMES: [&str; 39] = [
        "Button", "Calendar", "CheckBox", "ComboBox", "Edit", "Hyperlink", "Image", "ListItem", "List", "Menu",
        "MenuBar", "MenuItem", "ProgressBar", "RadioButton", "ScrollBar", "Slider", "Spinner", "StatusBar", "Tab",
        "TabItem", "Text", "ToolBar", "ToolTip", "Tree", "TreeItem", "Custom", "Group", "Thumb", "DataGrid",
        "DataItem", "Document", "SplitButton", "Window", "Pane", "Header", "HeaderItem", "Table", "TitleBar",
        "Separator",
    ];
    match id.checked_sub(50000).and_then(|i| usize::try_from(i).ok()).and_then(|i| NAMES.get(i)) {
        Some(name) => name,
        None => "Unknown",
    }
}

#[allow(unsafe_code)]
fn read(element: &IUIAutomationElement, depth: usize) -> RawNode {
    // SAFETY: property reads on a live element; any failure reads as empty text.
    unsafe {
        RawNode {
            depth,
            name: element.CurrentName().map(|s| s.to_string()).unwrap_or_default(),
            control_type: element
                .CurrentControlType()
                .map(|t: UIA_CONTROLTYPE_ID| format!("ControlType.{}", control_type_name(t.0)))
                .unwrap_or_default(),
            automation_id: element.CurrentAutomationId().map(|s| s.to_string()).unwrap_or_default(),
            class_name: element.CurrentClassName().map(|s| s.to_string()).unwrap_or_default(),
        }
    }
}

#[allow(unsafe_code)]
fn class_of(element: &IUIAutomationElement) -> String {
    // SAFETY: as in `read`.
    unsafe { element.CurrentClassName().map(|s| s.to_string()).unwrap_or_default() }
}

/// The browser-engine shell around a page: a focus there tells nothing about the page.
fn is_shell_chrome(class: &str) -> bool {
    let lower = class.to_lowercase();
    lower.contains("chrome_widgetwin")
        || lower.contains("chrome_renderwidgethosthwnd")
        || ["rootview", "clientview", "nonclientview", "winframeview"].contains(&lower.as_str())
}

/// The focused control and its ancestors, nearest first. Empty if nothing can be read.
#[allow(unsafe_code)]
pub fn focus_chain(ui: &IUIAutomation, window: WindowId) -> Vec<RawNode> {
    let deadline = Instant::now() + WALK_BUDGET;
    // SAFETY: COM calls on this worker thread; the window handle is only a handle.
    unsafe {
        let root = ui.ElementFromHandle(HWND(window.0 as *mut _)).ok();
        let focused = ui.GetFocusedElement().ok();
        if let (Some(focused), Some(root)) = (&focused, &root) {
            if is_under_window(ui, focused, root, window) && !is_shell_chrome(&class_of(focused)) {
                return chain_from(ui, focused);
            }
        }
        if let Some(root) = &root {
            if let Some(found) = find_best_descendant(ui, root, deadline) {
                return chain_from(ui, &found);
            }
        }
        focused.map(|f| chain_from(ui, &f)).unwrap_or_default()
    }
}

#[allow(unsafe_code)]
unsafe fn chain_from(ui: &IUIAutomation, start: &IUIAutomationElement) -> Vec<RawNode> {
    // SAFETY: live elements and a walker from this thread; a failed step ends the chain.
    unsafe {
        let mut chain = Vec::new();
        let Ok(walker) = ui.RawViewWalker() else { return vec![read(start, 0)] };
        let mut current = start.clone();
        for depth in 0..MAX_ANCESTORS {
            chain.push(read(&current, depth));
            match walker.GetParentElement(&current) {
                Ok(parent) => current = parent,
                Err(_) => break,
            }
        }
        chain
    }
}

/// Whether `element` lives under the window's own tree. Compared by element identity, not by
/// window handle: Electron focus nodes have no handle for 20 levels.
#[allow(unsafe_code)]
unsafe fn is_under_window(ui: &IUIAutomation, element: &IUIAutomationElement, root: &IUIAutomationElement, window: WindowId) -> bool {
    // SAFETY: live elements and walker; failures read as "not under".
    unsafe {
        let Ok(walker) = ui.RawViewWalker() else { return false };
        let target_pid = window_process_id(window);
        let mut current = element.clone();
        for _ in 0..MAX_MEMBERSHIP_DEPTH {
            if ui.CompareElements(&current, root).map(|b| b.as_bool()).unwrap_or(false) {
                return true;
            }
            if let Ok(handle) = current.CurrentNativeWindowHandle() {
                if !handle.0.is_null() {
                    if handle.0 as isize == window.0 {
                        return true;
                    }
                    if target_pid.is_some() && window_process_id(WindowId(handle.0 as isize)) == target_pid {
                        return true;
                    }
                }
            }
            match walker.GetParentElement(&current) {
                Ok(parent) => current = parent,
                Err(_) => return false,
            }
        }
        false
    }
}

#[allow(unsafe_code)]
fn children(ui_root: &IUIAutomationElement, condition: &windows::Win32::UI::Accessibility::IUIAutomationCondition) -> Vec<IUIAutomationElement> {
    // SAFETY: a live element; failures give no children.
    unsafe {
        let Ok(found) = ui_root.FindAll(TreeScope_Children, condition) else { return Vec::new() };
        let count = found.Length().unwrap_or(0);
        (0..count).filter_map(|i| found.GetElement(i).ok()).collect()
    }
}

#[allow(unsafe_code)]
fn has_keyboard_focus(element: &IUIAutomationElement) -> bool {
    // SAFETY: as in `read`.
    unsafe { element.CurrentHasKeyboardFocus().map(|b| b.as_bool()).unwrap_or(false) }
}

fn find_best_descendant(ui: &IUIAutomation, root: &IUIAutomationElement, deadline: Instant) -> Option<IUIAutomationElement> {
    let condition = true_condition(ui)?;
    find_focused(root, &condition, deadline).or_else(|| find_signature(root, &condition, deadline))
}

#[allow(unsafe_code)]
fn true_condition(ui: &IUIAutomation) -> Option<windows::Win32::UI::Accessibility::IUIAutomationCondition> {
    // The worker's own UI Automation object: making a new one each time cost a COM creation per read (audit #19).
    // SAFETY: a plain call on a live object of this thread.
    unsafe { ui.CreateTrueCondition().ok() }
}

fn find_focused(
    element: &IUIAutomationElement,
    condition: &windows::Win32::UI::Accessibility::IUIAutomationCondition,
    deadline: Instant,
) -> Option<IUIAutomationElement> {
    if Instant::now() > deadline {
        return None;
    }
    if has_keyboard_focus(element) {
        return Some(element.clone());
    }
    children(element, condition).iter().find_map(|child| find_focused(child, condition, deadline))
}

/// Class and name signatures only some IDE panels carry (the terminal's hidden text box, the agent
/// panel). Used when nothing reports the focus.
fn signature_priority(class: &str, name: &str) -> i32 {
    let (class, name) = (class.to_lowercase(), name.to_lowercase());
    if class.contains("xterm-helper-textarea") {
        40
    } else if class.contains("antigravity-agent-side-panel") {
        39
    } else if name == "message input" {
        38
    } else if name.contains("agent conversation") {
        37
    } else if class.contains("aislash-editor-input") {
        36
    } else if class.contains("xterm-helper") || class.contains("terminal xterm") {
        34
    } else if class.contains("composer-messages") || class.contains("composer-input") {
        33
    } else {
        0
    }
}

fn find_signature(
    root: &IUIAutomationElement,
    condition: &windows::Win32::UI::Accessibility::IUIAutomationCondition,
    deadline: Instant,
) -> Option<IUIAutomationElement> {
    struct Hit {
        element: IUIAutomationElement,
        priority: i32,
        depth: usize,
        focus: bool,
    }
    fn collect(
        element: &IUIAutomationElement,
        condition: &windows::Win32::UI::Accessibility::IUIAutomationCondition,
        depth: usize,
        deadline: Instant,
        hits: &mut Vec<Hit>,
    ) {
        if depth > SIGNATURE_DEPTH || Instant::now() > deadline {
            return;
        }
        let node = read(element, depth);
        let priority = signature_priority(&node.class_name, &node.name);
        if priority > 0 {
            hits.push(Hit { element: element.clone(), priority, depth, focus: has_keyboard_focus(element) });
        }
        for child in children(element, condition) {
            collect(&child, condition, depth + 1, deadline, hits);
        }
    }
    let mut hits = Vec::new();
    collect(root, condition, 0, deadline, &mut hits);
    hits.into_iter().max_by_key(|h| (h.focus, h.priority, h.depth)).map(|h| h.element)
}

/// Every control in the window (down to a depth and a count), with whether the keyboard focus is
/// at or just below it. For telling IDE panels apart by their names and classes.
pub fn scan_window(ui: &IUIAutomation, window: WindowId) -> Vec<RawScanNode> {
    let deadline = Instant::now() + WALK_BUDGET;
    #[allow(unsafe_code)]
    // SAFETY: a handle is only a handle; failure gives an empty scan.
    let Some(root) = (unsafe { ui.ElementFromHandle(HWND(window.0 as *mut _)).ok() }) else { return Vec::new() };
    let Some(condition) = true_condition(ui) else { return Vec::new() };
    let mut out = Vec::new();
    scan(&root, &condition, 0, deadline, &mut out);
    out
}

fn scan(
    element: &IUIAutomationElement,
    condition: &windows::Win32::UI::Accessibility::IUIAutomationCondition,
    depth: usize,
    deadline: Instant,
    out: &mut Vec<RawScanNode>,
) {
    if depth > SIGNATURE_DEPTH || out.len() >= MAX_SCAN_NODES || Instant::now() > deadline {
        return;
    }
    let node = read(element, depth);
    out.push(RawScanNode {
        depth,
        name: node.name,
        class_name: node.class_name,
        automation_id: node.automation_id,
        focus_within: focus_within(element, condition, 0, deadline),
    });
    for child in children(element, condition) {
        scan(&child, condition, depth + 1, deadline, out);
    }
}

fn focus_within(
    element: &IUIAutomationElement,
    condition: &windows::Win32::UI::Accessibility::IUIAutomationCondition,
    depth: usize,
    deadline: Instant,
) -> bool {
    if depth > 6 || Instant::now() > deadline {
        return false;
    }
    has_keyboard_focus(element)
        || children(element, condition).iter().any(|child| focus_within(child, condition, depth + 1, deadline))
}

/// A control on screen, for screen control (voice clicks): its type, name and where it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UiElement {
    pub name: String,
    /// `Button`, `ListItem`, `Edit`, … (no "ControlType." prefix).
    pub role: String,
    /// Screen pixels: left, top, right, bottom.
    pub rect: (i32, i32, i32, i32),
    pub focused: bool,
    pub selected: bool,
}

/// Most controls read from one window.
const MAX_ELEMENTS: usize = 1500;
/// A screen-control read gives up after this long and returns what it has.
const ELEMENTS_BUDGET: Duration = Duration::from_millis(1500);
const MAX_ELEMENT_DEPTH: usize = 60;

/// The visible, enabled controls of `window`. The tree is walked one level per call, and a branch
/// that lies outside the window is never opened: WhatsApp keeps its whole chat history in the tree
/// (31,000 controls, 15 s to read in one go; owner's PC 2026-12-15). Password fields are left out.
#[allow(unsafe_code)]
pub fn screen_elements(ui: &IUIAutomation, window: WindowId) -> Vec<UiElement> {
    use windows::Win32::UI::Accessibility::*;
    // SAFETY: calls on live COM objects of this thread; any failure gives an empty or shorter list.
    unsafe {
        let Ok(root) = ui.ElementFromHandle(HWND(window.0 as *mut _)) else { return Vec::new() };
        let Ok(frame) = root.CurrentBoundingRectangle() else { return Vec::new() };
        let Ok(request) = ui.CreateCacheRequest() else { return Vec::new() };
        for id in [
            UIA_NamePropertyId,
            UIA_ControlTypePropertyId,
            UIA_BoundingRectanglePropertyId,
            UIA_IsOffscreenPropertyId,
            UIA_IsEnabledPropertyId,
            UIA_IsPasswordPropertyId,
            UIA_HasKeyboardFocusPropertyId,
            UIA_SelectionItemIsSelectedPropertyId,
        ] {
            let _ = request.AddProperty(id);
        }
        let Some(condition) = true_condition(ui) else { return Vec::new() };
        let frame = (frame.left, frame.top, frame.right, frame.bottom);
        let deadline = Instant::now() + ELEMENTS_BUDGET;
        let mut out = Vec::new();
        let mut stack = vec![(root, 0usize)];
        while let Some((parent, depth)) = stack.pop() {
            if depth > MAX_ELEMENT_DEPTH || out.len() >= MAX_ELEMENTS || Instant::now() > deadline {
                break;
            }
            let Ok(found) = parent.FindAllBuildCache(TreeScope_Children, &condition, &request) else { continue };
            let count = found.Length().unwrap_or(0);
            let mut next = Vec::new();
            for i in 0..count {
                let Ok(e) = found.GetElement(i) else { continue };
                let yes = |b: windows::core::Result<windows::core::BOOL>| b.is_ok_and(|b| b.as_bool());
                let Ok(r) = e.CachedBoundingRectangle() else { continue };
                let rect = (r.left, r.top, r.right, r.bottom);
                // A box of no size (WhatsApp's page wrapper) says nothing about where its contents are:
                // look inside, but it is no target itself.
                let sized = rect.2 > rect.0 && rect.3 > rect.1;
                // Outside the window (scrolled away, minimised): neither it nor anything inside it is seen.
                if sized && (yes(e.CachedIsOffscreen()) || !overlaps(rect, frame)) {
                    continue;
                }
                next.push(e.clone());
                if !sized || !yes(e.CachedIsEnabled()) || yes(e.CachedIsPassword()) {
                    continue;
                }
                let selected = e
                    .GetCachedPropertyValue(UIA_SelectionItemIsSelectedPropertyId)
                    .ok()
                    .and_then(|v| bool::try_from(&v).ok())
                    .unwrap_or(false);
                out.push(UiElement {
                    name: e.CachedName().map(|s| s.to_string()).unwrap_or_default(),
                    role: e.CachedControlType().map(|t| control_type_name(t.0).to_string()).unwrap_or_default(),
                    rect: clip(rect, frame),
                    focused: yes(e.CachedHasKeyboardFocus()),
                    selected,
                });
            }
            // Pushed in reverse, so the walk goes on in screen order.
            stack.extend(next.into_iter().rev().map(|e| (e, depth + 1)));
        }
        out
    }
}

/// How [`act_at`] pressed a control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    /// Through UI Automation: the pointer never moved.
    Invoked,
    /// The text box has the keyboard focus.
    Focused,
    /// It offers no way to be pressed: the caller clicks with the pointer instead.
    No,
}

/// Press the control at screen point `(x, y)` without the mouse: its Invoke, Toggle or default
/// action, trying the control and then up to two parents (a click on a chat's name text should
/// press the chat). `focus`: give it the keyboard focus instead (a text box to type into).
#[allow(unsafe_code)]
pub fn act_at(ui: &IUIAutomation, x: i32, y: i32, focus: bool) -> Pressed {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Accessibility::*;
    // SAFETY: calls on live COM objects of this thread; each failure moves on to the next way.
    unsafe {
        let Ok(mut element) = ui.ElementFromPoint(POINT { x, y }) else { return Pressed::No };
        if focus {
            if element.SetFocus().is_err() {
                return Pressed::No;
            }
            // Web apps move their caret a moment later (WhatsApp: the first paste after a focus was
            // lost, owner test 2026-12-16). Done only once the focus reads back on this box.
            let rect = element.CurrentBoundingRectangle().ok();
            for _ in 0..12 {
                std::thread::sleep(Duration::from_millis(50));
                let here = ui.GetFocusedElement().ok().and_then(|f| f.CurrentBoundingRectangle().ok());
                if rect.is_some() && here == rect {
                    return Pressed::Focused;
                }
            }
            return Pressed::No;
        }
        let Ok(walker) = ui.ControlViewWalker() else { return Pressed::No };
        for _ in 0..3 {
            if element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).is_ok_and(|p| p.Invoke().is_ok()) {
                return Pressed::Invoked;
            }
            if element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId).is_ok_and(|p| p.Toggle().is_ok()) {
                return Pressed::Invoked;
            }
            if element
                .GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId)
                .is_ok_and(|p| p.CurrentDefaultAction().is_ok_and(|a| !a.is_empty()) && p.DoDefaultAction().is_ok())
            {
                return Pressed::Invoked;
            }
            match walker.GetParentElement(&element) {
                // Never press a whole page or window for a control that would not press.
                Ok(parent) if !parent.CurrentControlType().is_ok_and(|t| [UIA_DocumentControlTypeId, UIA_PaneControlTypeId, UIA_WindowControlTypeId].contains(&t)) => element = parent,
                _ => break,
            }
        }
        Pressed::No
    }
}

/// Whether two rectangles (left, top, right, bottom) share any area.
fn overlaps(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// The part of `a` inside `b`, so a click on its centre lands on what is visible.
fn clip(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_controls_inside_the_window_count_and_are_clipped_to_it() {
        let window = (0, 0, 1000, 800);
        assert!(overlaps((10, 10, 50, 50), window));
        assert!(!overlaps((0, 900, 100, 950), window)); // scrolled below
        assert!(!overlaps((-32000, -32000, -31000, -31000), window)); // minimised
        assert_eq!(clip((900, 700, 1200, 900), window), (900, 700, 1000, 800));
    }

    #[test]
    fn control_type_ids_have_their_programmatic_names() {
        assert_eq!(control_type_name(50004), "Edit");
        assert_eq!(control_type_name(50030), "Document");
        assert_eq!(control_type_name(50033), "Pane");
        assert_eq!(control_type_name(50024), "TreeItem");
        assert_eq!(control_type_name(1), "Unknown");
        assert_eq!(control_type_name(-5), "Unknown");
    }

    #[test]
    fn the_shell_around_a_page_is_recognised() {
        for class in ["Chrome_WidgetWin_1", "Chrome_RenderWidgetHostHWND", "RootView", "ClientView", "WinFrameView"] {
            assert!(is_shell_chrome(class), "{class}");
        }
        assert!(!is_shell_chrome("xterm-helper-textarea"));
        assert!(!is_shell_chrome(""));
    }

    #[test]
    fn signatures_rank_the_terminal_text_box_first() {
        assert!(signature_priority("xterm-helper-textarea", "") > signature_priority("composer-input", ""));
        assert_eq!(signature_priority("monaco-editor", "x"), 0);
        assert_eq!(signature_priority("", "Message input"), 38);
    }
}
