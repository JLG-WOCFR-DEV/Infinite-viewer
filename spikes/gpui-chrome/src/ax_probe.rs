//! In-process NSAccessibility probe (macOS only).
//!
//! Reads the tree that AccessKit's macOS adapter vends to VoiceOver, by sending the same
//! NSAccessibility messages an assistive client sends, from inside the app. This sidesteps the
//! TCC Accessibility permission an out-of-process AX client needs, but it is *not* VoiceOver:
//! speech output, rotor behaviour and VO-key navigation still need the manual protocol in
//! REPORT.md.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send, sel};
use objc2_foundation::{NSArray, NSString};

#[derive(Debug, Clone, serde::Serialize)]
pub struct AxNode {
    pub role: Option<String>,
    pub subrole: Option<String>,
    pub role_description: Option<String>,
    pub label: Option<String>,
    pub title: Option<String>,
    pub value: Option<String>,
    pub identifier: Option<String>,
    pub selected: Option<bool>,
    pub enabled: Option<bool>,
    pub expanded: Option<bool>,
    pub focused: Option<bool>,
    pub child_count: usize,
    pub children: Vec<AxNode>,
}

fn responds(obj: &AnyObject, selector: objc2::runtime::Sel) -> bool {
    let yes: Bool = unsafe { msg_send![obj, respondsToSelector: selector] };
    yes.as_bool()
}

fn ns_string(value: Option<Retained<NSString>>) -> Option<String> {
    value.map(|s| s.to_string()).filter(|s| !s.is_empty())
}

fn describe(value: Option<Retained<AnyObject>>) -> Option<String> {
    let value = value?;
    let description: Option<Retained<NSString>> = unsafe { msg_send![&*value, description] };
    ns_string(description)
}

macro_rules! string_attr {
    ($obj:expr, $sel:ident) => {
        if responds($obj, sel!($sel)) {
            ns_string(unsafe { msg_send![$obj, $sel] })
        } else {
            None
        }
    };
}

macro_rules! bool_attr {
    ($obj:expr, $sel:ident) => {
        if responds($obj, sel!($sel)) {
            let value: Bool = unsafe { msg_send![$obj, $sel] };
            Some(value.as_bool())
        } else {
            None
        }
    };
}

pub fn node(obj: &AnyObject, depth: usize, max_children: usize) -> AxNode {
    let children: Option<Retained<NSArray<AnyObject>>> = if responds(obj, sel!(accessibilityChildren)) {
        unsafe { msg_send![obj, accessibilityChildren] }
    } else {
        None
    };
    let child_count = children.as_ref().map_or(0, |c| c.count());
    let value = if responds(obj, sel!(accessibilityValue)) {
        describe(unsafe { msg_send![obj, accessibilityValue] })
    } else {
        None
    };
    AxNode {
        role: string_attr!(obj, accessibilityRole),
        subrole: string_attr!(obj, accessibilitySubrole),
        role_description: string_attr!(obj, accessibilityRoleDescription),
        label: string_attr!(obj, accessibilityLabel),
        title: string_attr!(obj, accessibilityTitle),
        value,
        identifier: string_attr!(obj, accessibilityIdentifier),
        selected: bool_attr!(obj, isAccessibilitySelected),
        enabled: bool_attr!(obj, isAccessibilityEnabled),
        expanded: bool_attr!(obj, isAccessibilityExpanded),
        focused: bool_attr!(obj, isAccessibilityFocused),
        child_count,
        children: match (&children, depth) {
            (Some(children), d) if d > 0 => children
                .iter()
                .take(max_children)
                .map(|child| node(&child, d - 1, max_children))
                .collect(),
            _ => vec![],
        },
    }
}

fn shared_app() -> Retained<AnyObject> {
    unsafe { msg_send![class!(NSApplication), sharedApplication] }
}

/// The key window's NSAccessibility subtree (content view, which AccessKit backs).
pub fn window_tree(depth: usize, max_children: usize) -> Option<AxNode> {
    let app = shared_app();
    let window: Option<Retained<AnyObject>> = unsafe { msg_send![&*app, keyWindow] };
    let window = window.or_else(|| {
        let windows: Retained<NSArray<AnyObject>> = unsafe { msg_send![&*app, windows] };
        windows.iter().next()
    })?;
    Some(node(&window, depth, max_children))
}

/// What VoiceOver would land on: the application's focused UI element.
pub fn focused() -> Option<AxNode> {
    let app = shared_app();
    let focused: Option<Retained<AnyObject>> = unsafe { msg_send![&*app, accessibilityFocusedUIElement] };
    focused.map(|f| node(&f, 0, 0))
}

/// Deepest node in `tree` that reports `isAccessibilityFocused`.
pub fn find_focused(tree: &AxNode) -> Option<AxNode> {
    if let Some(found) = tree.children.iter().find_map(find_focused) {
        return Some(found);
    }
    if tree.focused == Some(true) {
        let mut leaf = tree.clone();
        leaf.children.clear();
        return Some(leaf);
    }
    None
}

/// Whether the app is frontmost: AccessKit reports focus only while its view is focused.
pub fn app_is_active() -> bool {
    let app = shared_app();
    let active: Bool = unsafe { msg_send![&*app, isActive] };
    active.as_bool()
}
