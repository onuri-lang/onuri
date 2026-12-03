//! The `host.web` binding (ADR-0021 decision 3): the stage-0 DOM imports of
//! `interp/src/web.rs`, which the Web litmus programs L1 and L2 declare as
//! plain `extern fn`s with `i32` node handles, bound to the generated shim.
//!
//! `host.web`'s own documentation says each of its imports "stands for one
//! import that the shim forwards to one DOM call, plus the text conversion
//! that call needs". This module is that forwarding: each extern becomes a
//! small generated Wasm function (the glue) that calls one allowlisted JS
//! operation of the shim ([`crate::shim::allow`], W9) and keeps the node in
//! the module's **owned** `externref` table (RFC-0011 §4.4, §4.6). A node
//! handle is an owned handle (`dom_release` frees it), so the `i32` the
//! program holds is `(generation << 16) | slot` and every use is checked
//! (`js_bad_handle`). Tag and event codes become the allowlisted names in
//! Wasm data; the shim checks them again at run time (`js_denied_tag`,
//! `js_denied_event`). The shim stays generated and thin (W3): the glue is
//! Wasm, not JS.
//!
//! | Extern | JS operation (shim import) |
//! |---|---|
//! | `dom_body() -> i32` | `document.querySelector("body")`; `null` stops the instance (`js_bad_value`) |
//! | `dom_create(tag: u32) -> i32` | `document.createElement(name)`; an unknown code stops it (`js_bad_code`) |
//! | `dom_append(parent, child)` | `parent.appendChild(child)` |
//! | `dom_replace(old, new)` | `old.replaceWith(new)` |
//! | `dom_remove(node)` | `node.remove()` |
//! | `dom_release(node)` | none: frees the owned slot |
//! | `dom_set_text(node, p, n)` | `node.textContent = <UTF-8 p[0..n]>` |
//! | `dom_set_value(node, p, n)` | `node.value = <UTF-8 p[0..n]>` |
//! | `dom_listen(node, kind)` | a listener closure from the shim: `node.addEventListener(name, () => on_event(node, kind))` (scheduling, RFC-0011 §4.6) |
//! | `dom_get_value(node, p, cap) -> u32` | `node.value`, then the lossy text read of RFC-0011 §4.9 (`read_utf8_lossy`, the one `host.web` models) |

use onuri_interp::ir::Ty;

use crate::shim::{ImportParam, JsOp, JsType, ShimImport, TextIn};

/// Tag codes of `host.web` (`interp::web::tag`), by code - 1.
pub const TAGS: &[&str] = &["div", "span", "button", "h1", "p", "li", "textarea"];
/// Event codes of `host.web` (`interp::web::ev`), by code - 1.
pub const EVENTS: &[&str] = &["click", "input"];
/// The export a listener calls: `on_event(node: i32, kind: u32)`.
pub const ON_EVENT: &str = "on_event";

/// What the glue of one extern does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Recipe {
    Body,
    Create,
    /// A method on the first handle with the other handles as arguments.
    Method(&'static str),
    /// Sets a text property of the first handle.
    SetText(&'static str),
    Listen,
    GetValue,
    Release,
}

/// One `host.web` extern: its name, IR signature and glue.
#[derive(Debug)]
pub(crate) struct HostFn {
    pub name: &'static str,
    pub params: &'static [P],
    pub ret: P,
    pub recipe: Recipe,
}

/// IR parameter kinds of `host.web`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum P {
    Unit,
    I32,
    U32,
    /// `ptr<u8>`
    Bytes,
}

impl P {
    pub fn matches(self, t: &Ty) -> bool {
        match self {
            P::Unit => *t == Ty::Unit,
            P::I32 => matches!(
                t,
                Ty::Int {
                    signed: true,
                    bits: 32
                }
            ),
            P::U32 => matches!(
                t,
                Ty::Int {
                    signed: false,
                    bits: 32
                }
            ),
            P::Bytes => matches!(
                t,
                Ty::Ptr { pointee, .. } if matches!(**pointee, Ty::Int { signed: false, bits: 8 })
            ),
        }
    }
}

pub(crate) const HOST: &[HostFn] = &[
    HostFn {
        name: "dom_body",
        params: &[],
        ret: P::I32,
        recipe: Recipe::Body,
    },
    HostFn {
        name: "dom_create",
        params: &[P::U32],
        ret: P::I32,
        recipe: Recipe::Create,
    },
    HostFn {
        name: "dom_append",
        params: &[P::I32, P::I32],
        ret: P::Unit,
        recipe: Recipe::Method("appendChild"),
    },
    HostFn {
        name: "dom_replace",
        params: &[P::I32, P::I32],
        ret: P::Unit,
        recipe: Recipe::Method("replaceWith"),
    },
    HostFn {
        name: "dom_remove",
        params: &[P::I32],
        ret: P::Unit,
        recipe: Recipe::Method("remove"),
    },
    HostFn {
        name: "dom_release",
        params: &[P::I32],
        ret: P::Unit,
        recipe: Recipe::Release,
    },
    HostFn {
        name: "dom_set_text",
        params: &[P::I32, P::Bytes, P::U32],
        ret: P::Unit,
        recipe: Recipe::SetText("textContent"),
    },
    HostFn {
        name: "dom_set_value",
        params: &[P::I32, P::Bytes, P::U32],
        ret: P::Unit,
        recipe: Recipe::SetText("value"),
    },
    HostFn {
        name: "dom_listen",
        params: &[P::I32, P::U32],
        ret: P::Unit,
        recipe: Recipe::Listen,
    },
    HostFn {
        name: "dom_get_value",
        params: &[P::I32, P::Bytes, P::U32],
        ret: P::U32,
        recipe: Recipe::GetValue,
    },
];

pub(crate) fn find(name: &str) -> Option<&'static HostFn> {
    HOST.iter().find(|h| h.name == name)
}

/// The JS imports the glue of `h` calls: shim imports (named after the
/// extern) and text-in helpers.
pub(crate) fn imports(h: &HostFn) -> (Option<ShimImport>, Option<TextIn>) {
    let handle = ImportParam::Val(JsType::Handle);
    let imp = |op: JsOp, params: Vec<ImportParam>, result: Option<JsType>| ShimImport {
        wasm_name: h.name.into(),
        op,
        params,
        result,
    };
    match h.recipe {
        Recipe::Body => (
            Some(imp(
                JsOp::Call("document.querySelector".into()),
                vec![ImportParam::Str],
                Some(JsType::OptHandle),
            )),
            None,
        ),
        Recipe::Create => (
            Some(imp(
                JsOp::Call("document.createElement".into()),
                vec![ImportParam::Str],
                Some(JsType::Handle),
            )),
            None,
        ),
        Recipe::Method(name) => (
            Some(imp(
                JsOp::Method(name.into()),
                vec![handle; h.params.len()],
                None,
            )),
            None,
        ),
        Recipe::SetText(prop) => (
            Some(imp(
                JsOp::Set(prop.into()),
                vec![handle, ImportParam::Str],
                None,
            )),
            None,
        ),
        Recipe::Listen => (
            Some(imp(
                JsOp::Listen(ON_EVENT.into()),
                vec![
                    handle,
                    ImportParam::Str,
                    ImportParam::Val(JsType::I32),
                    ImportParam::Val(JsType::U32),
                ],
                None,
            )),
            None,
        ),
        Recipe::GetValue => (
            Some(imp(
                JsOp::Get("value".into()),
                vec![handle],
                Some(JsType::Handle),
            )),
            Some(TextIn::Utf8Lossy),
        ),
        Recipe::Release => (None, None),
    }
}

/// The static strings the glue passes as `&str`: `"body"`, then the tag
/// names, then the event names, and per tag and per event its (offset,
/// length) as two bytes. Returns (bytes, offset of the tag table, offset of
/// the event table).
pub(crate) fn strings() -> (Vec<u8>, u32, u32) {
    let mut s = b"body".to_vec();
    let mut spans = Vec::new();
    for n in TAGS.iter().chain(EVENTS) {
        spans.push((s.len() as u8, n.len() as u8));
        s.extend_from_slice(n.as_bytes());
    }
    let tags = s.len() as u32;
    for (o, l) in &spans {
        s.extend([*o, *l]);
    }
    let events = tags + 2 * TAGS.len() as u32;
    (s, tags, events)
}
