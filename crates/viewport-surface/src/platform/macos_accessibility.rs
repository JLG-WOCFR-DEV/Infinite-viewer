//! In-process `NSAccessibility` probe for the autotest (macOS).
//!
//! It sends the messages an assistive client sends, from inside the app, so it reads the tree GPUI's `AccessKit`
//! adapter vends to `VoiceOver` without the TCC Accessibility permission an out-of-process client needs. It is not
//! `VoiceOver`: speech, the rotor and VO-key navigation stay manual checks.

#![allow(
    unsafe_code,
    reason = "NSAccessibility getters sent to AccessKit's informal-protocol objects, on the main thread"
)]

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, Sel};
use objc2::{msg_send, sel};
use objc2_foundation::{NSArray, NSString};

/// One node of the `NSAccessibility` tree, with the attributes `VoiceOver` announces.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct AxNode {
    pub role: Option<String>,
    pub subrole: Option<String>,
    pub label: Option<String>,
    pub title: Option<String>,
    pub value: Option<String>,
    pub identifier: Option<String>,
    pub selected: Option<bool>,
    pub enabled: Option<bool>,
    pub focused: Option<bool>,
    /// Children the element reports, including those beyond the probe's limit.
    pub child_count: usize,
    pub children: Vec<Self>,
}

fn responds(object: &AnyObject, selector: Sel) -> bool {
    // SAFETY: every Objective-C object answers `respondsToSelector:`.
    let yes: Bool = unsafe { msg_send![object, respondsToSelector: selector] };
    yes.as_bool()
}

fn non_empty(value: Option<Retained<NSString>>) -> Option<String> {
    value.map(|text| text.to_string()).filter(|text| !text.is_empty())
}

macro_rules! string_attribute {
    ($object:expr, $selector:ident) => {
        if responds($object, sel!($selector)) {
            // SAFETY: the `NSAccessibility` string getters return an optional `NSString`.
            non_empty(unsafe { msg_send![$object, $selector] })
        } else {
            None
        }
    };
}

macro_rules! bool_attribute {
    ($object:expr, $selector:ident) => {
        if responds($object, sel!($selector)) {
            // SAFETY: the `NSAccessibility` predicates return `BOOL`.
            let value: Bool = unsafe { msg_send![$object, $selector] };
            Some(value.as_bool())
        } else {
            None
        }
    };
}

fn value(object: &AnyObject) -> Option<String> {
    if !responds(object, sel!(accessibilityValue)) {
        return None;
    }
    // SAFETY: `accessibilityValue` returns an optional object (string, number…).
    let value: Option<Retained<AnyObject>> = unsafe { msg_send![object, accessibilityValue] };
    let value = value?;
    // SAFETY: every object answers `description` with an `NSString`.
    non_empty(unsafe { msg_send![&*value, description] })
}

/// Reads `object` and its descendants, `depth` levels deep, at most `max_children` children per node.
#[must_use]
pub fn node(object: &AnyObject, depth: usize, max_children: usize) -> AxNode {
    let children: Option<Retained<NSArray<AnyObject>>> = if responds(object, sel!(accessibilityChildren)) {
        // SAFETY: `accessibilityChildren` returns an optional array of accessibility elements.
        unsafe { msg_send![object, accessibilityChildren] }
    } else {
        None
    };
    let child_count = children.as_ref().map_or(0, |children| children.count());
    AxNode {
        role: string_attribute!(object, accessibilityRole),
        subrole: string_attribute!(object, accessibilitySubrole),
        label: string_attribute!(object, accessibilityLabel),
        title: string_attribute!(object, accessibilityTitle),
        value: value(object),
        identifier: string_attribute!(object, accessibilityIdentifier),
        selected: bool_attribute!(object, isAccessibilitySelected),
        enabled: bool_attribute!(object, isAccessibilityEnabled),
        focused: bool_attribute!(object, isAccessibilityFocused),
        child_count,
        children: match children {
            Some(children) if depth > 0 => children
                .iter()
                .take(max_children)
                .map(|child| node(&child, depth - 1, max_children))
                .collect(),
            _ => Vec::new(),
        },
    }
}

/// The element `AppKit` reports as focused, as `VoiceOver` asks it (`accessibilityFocusedUIElement` on the
/// application), with the roles and names of its ancestors up to the window.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct AxFocus {
    pub element: Option<AxNode>,
    /// Ancestors, nearest first, as `Role "name"`.
    pub ancestors: Vec<String>,
    /// Class of the key window's first responder, which `AppKit` asks for the focused element.
    pub first_responder: Option<String>,
    /// What the key window's content view (GPUI's view, home of the `AccessKit` adapter) reports as focused.
    pub content_view_focus: Option<AxNode>,
}

fn describe(node: &AxNode) -> String {
    let role = node.role.as_deref().unwrap_or("?").trim_start_matches("AX");
    node.label
        .as_ref()
        .or(node.title.as_ref())
        .map_or_else(|| role.to_owned(), |name| format!("{role} {name:?}"))
}

fn parent(object: &AnyObject) -> Option<Retained<AnyObject>> {
    if !responds(object, sel!(accessibilityParent)) {
        return None;
    }
    // SAFETY: `accessibilityParent` returns an optional accessibility element.
    unsafe { msg_send![object, accessibilityParent] }
}

/// Reads the focused element of `application` (the `NSApplication`).
#[must_use]
pub fn focus(application: &AnyObject) -> AxFocus {
    if !responds(application, sel!(accessibilityFocusedUIElement)) {
        return AxFocus::default();
    }
    // SAFETY: `accessibilityFocusedUIElement` returns an optional accessibility element.
    let focused: Option<Retained<AnyObject>> =
        unsafe { msg_send![application, accessibilityFocusedUIElement] };
    let Some(focused) = focused else {
        return AxFocus::default();
    };
    let mut ancestors = Vec::new();
    let mut current = parent(&focused);
    while let Some(object) = current {
        let ancestor = node(&object, 0, 0);
        ancestors.push(describe(&ancestor));
        if ancestor.role.as_deref() == Some("AXWindow") || ancestors.len() >= 12 {
            break;
        }
        current = parent(&object);
    }
    let (first_responder, content_view_focus) = key_window_details(application);
    AxFocus {
        element: Some(node(&focused, 0, 0)),
        ancestors,
        first_responder,
        content_view_focus,
    }
}

fn class_name(object: &AnyObject) -> String {
    object.class().name().to_string_lossy().into_owned()
}

fn key_window_details(application: &AnyObject) -> (Option<String>, Option<AxNode>) {
    // SAFETY: `keyWindow` returns an optional window.
    let window: Option<Retained<AnyObject>> = unsafe { msg_send![application, keyWindow] };
    let Some(window) = window else {
        return (None, None);
    };
    // SAFETY: `firstResponder` returns an optional responder; `contentView` an optional view.
    let responder: Option<Retained<AnyObject>> = unsafe { msg_send![&*window, firstResponder] };
    // SAFETY: as above.
    let content: Option<Retained<AnyObject>> = unsafe { msg_send![&*window, contentView] };
    let content_focus = content.and_then(|view| {
        if !responds(&view, sel!(accessibilityFocusedUIElement)) {
            return None;
        }
        // SAFETY: `accessibilityFocusedUIElement` returns an optional accessibility element.
        let focused: Option<Retained<AnyObject>> =
            unsafe { msg_send![&*view, accessibilityFocusedUIElement] };
        focused.map(|element| node(&element, 0, 0))
    });
    (responder.map(|responder| class_name(&responder)), content_focus)
}
