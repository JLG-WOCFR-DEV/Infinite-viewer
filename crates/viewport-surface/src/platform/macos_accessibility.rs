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
