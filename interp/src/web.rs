//! `host.web`: a simulated DOM for the Web litmus programs (domains/web/VALUES.md).
//!
//! The program is a Wasm-style module: it has no `#[entry]`, and the host drives it only through
//! its exports (`Machine::call_export`), as the generated JS shim will (ADR-0010 decision 10).
//! Each extern below stands for one import that the shim forwards to one DOM call, plus the
//! text conversion that call needs. The host keeps no program logic.
//!
//! Externs (handles are `i32`; tags and event kinds are `u32` codes, see [`tag`] and [`ev`]):
//! - `@dom_body() -> i32`: `document.body`
//! - `@dom_create(u32 tag) -> i32`: `document.createElement`
//! - `@dom_append(i32 parent, i32 child)`: `parent.appendChild(child)`
//! - `@dom_replace(i32 old, i32 new)`: `old.replaceWith(new)`; `old` is detached, not released
//! - `@dom_remove(i32 node)`: `node.remove()`; the node is detached, not released
//! - `@dom_release(i32 node)`: the program gives up its handle (the shim frees the table slot)
//! - `@dom_set_text(i32 node, ptr<u8> p, u32 n)`: `node.textContent = <UTF-8 bytes p[0..n]>`;
//!   like the DOM, this detaches every child of `node`
//! - `@dom_listen(i32 node, u32 kind)`: `node.addEventListener(kind, () => on_event(node, kind))`
//! - `@dom_get_value(i32 node, ptr<u8> p, u32 cap) -> u32`: the UTF-8 length of `node.value`;
//!   the bytes are written to `p` only when they fit in `cap`
//! - `@dom_set_value(i32 node, ptr<u8> p, u32 n)`: `node.value = <UTF-8 bytes p[0..n]>`
//!
//! **Handles** follow RFC-0011's owned handles: a handle the program got from `dom_create` (or
//! `dom_body`) is the program's until it calls `dom_release`, which the program does when the
//! value that owns the handle is dropped. Removing or replacing a node only detaches it. A
//! released handle cannot be used again. [`WebHost::finish`] fails on every node that is not
//! reachable from `body` and whose handle was not released: in a browser only a collector could
//! reclaim it (W6).
//!
//! **Events** go only to the node a listener is on: there is no capture or bubbling, and one
//! node has at most one listener per event kind (a second `dom_listen` is an error).
//!
//! **Text** crosses as UTF-8 in program memory. Going out, the bytes must be valid UTF-8 (the
//! program can only hand out what it holds as `&str`); invalid bytes are an error here, as
//! `TextDecoder` with `fatal: true` would throw. Coming in, a JS string is UTF-16 and may hold
//! lone surrogates: `dom_get_value` converts each one to U+FFFD. That is the explicit lossy form
//! of RFC-0011 section 4.9 (`read_str_lossy`), which a text field chooses; the checked default
//! comes with the generated shim. A `textarea` value never holds CR: like a browser, the host
//! turns CRLF and a lone CR into LF when the value is set.

use std::collections::{HashMap, HashSet};

use crate::Diag;
use crate::interp::{Ext, Host, Machine, Memory, Outcome, Val};

/// Element tags for `@dom_create`.
pub mod tag {
    pub const DIV: u32 = 1;
    pub const SPAN: u32 = 2;
    pub const BUTTON: u32 = 3;
    pub const H1: u32 = 4;
    pub const P: u32 = 5;
    pub const LI: u32 = 6;
    pub const TEXTAREA: u32 = 7;

    pub fn name(t: u32) -> Option<&'static str> {
        Some(match t {
            DIV => "div",
            SPAN => "span",
            BUTTON => "button",
            H1 => "h1",
            P => "p",
            LI => "li",
            TEXTAREA => "textarea",
            _ => return None,
        })
    }
}

/// Event kinds for `@dom_listen` and the `on_event` export.
pub mod ev {
    pub const CLICK: u32 = 1;
    pub const INPUT: u32 = 2;

    pub fn name(k: u32) -> Option<&'static str> {
        Some(match k {
            CLICK => "click",
            INPUT => "input",
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
struct Node {
    tag: u32,
    text: String,
    /// `value` of a `textarea`, as JS holds it: UTF-16 code units.
    value: Vec<u16>,
    parent: Option<i32>,
    children: Vec<i32>,
    listeners: Vec<u32>,
    /// The program gave up its handle (`dom_release`).
    released: bool,
}

impl Node {
    fn new(tag: u32) -> Self {
        Node {
            tag,
            text: String::new(),
            value: Vec::new(),
            parent: None,
            children: Vec::new(),
            listeners: Vec::new(),
            released: false,
        }
    }
}

/// The simulated DOM and a trace of every call the program made into it.
pub struct WebHost {
    nodes: HashMap<i32, Node>,
    next_id: i32,
    body: i32,
    /// One line per import call and per dispatched event, in order (see the tests for the form).
    /// Handles are numbered here in creation order. A real run on Node.js (criterion 2c) gets
    /// its slot numbers from the shim's table, so the two traces are compared after renaming
    /// each handle by its first appearance (first-use renumbering), not number for number.
    pub trace: Vec<String>,
    /// Import calls made so far (W2: none before the first export call).
    pub calls: u64,
}

impl Default for WebHost {
    fn default() -> Self {
        Self::new()
    }
}

fn int(v: &Val) -> Result<u64, String> {
    match v {
        Val::Int { v, .. } => Ok(*v),
        other => Err(format!("expected an integer argument, got {other:?}")),
    }
}

fn handle(v: &Val) -> Result<i32, String> {
    match v {
        Val::Int {
            v,
            signed: true,
            bits: 32,
        } => Ok(*v as u32 as i32),
        other => Err(format!("expected an i32 node handle, got {other:?}")),
    }
}

fn i32v(v: i32) -> Val {
    Val::Int {
        v: v as u32 as u64,
        signed: true,
        bits: 32,
    }
}

fn u32v(v: u32) -> Val {
    Val::Int {
        v: v as u64,
        signed: false,
        bits: 32,
    }
}

/// A JS string as UTF-8, each lone surrogate becoming U+FFFD (RFC-0011 `read_str_lossy`).
pub fn js_to_utf8(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

/// What a `textarea` stores when its value is set: CRLF and a lone CR become LF.
fn normalize_newlines(units: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        if units[i] == 13 {
            out.push(10);
            if units.get(i + 1) == Some(&10) {
                i += 1;
            }
        } else {
            out.push(units[i]);
        }
        i += 1;
    }
    out
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            _ => out.push(c),
        }
    }
}

impl WebHost {
    pub fn new() -> Self {
        let body = 1;
        let mut nodes = HashMap::new();
        nodes.insert(body, Node::new(tag::DIV));
        WebHost {
            nodes,
            next_id: body + 1,
            body,
            trace: Vec::new(),
            calls: 0,
        }
    }

    /// A node whose handle the program still holds.
    fn node(&self, id: i32) -> Result<&Node, String> {
        match self.nodes.get(&id) {
            Some(n) if !n.released => Ok(n),
            Some(_) => Err(format!("node {id} was released")),
            None => Err(format!("node {id} does not exist")),
        }
    }

    fn node_mut(&mut self, id: i32) -> Result<&mut Node, String> {
        match self.nodes.get_mut(&id) {
            Some(n) if !n.released => Ok(n),
            Some(_) => Err(format!("node {id} was released")),
            None => Err(format!("node {id} does not exist")),
        }
    }

    /// Whether `node` has a listener for `kind`.
    pub fn listening(&self, node: i32, kind: u32) -> bool {
        self.nodes
            .get(&node)
            .is_some_and(|n| !n.released && n.listeners.contains(&kind))
    }

    /// Nodes with tag `t` attached under `body`, in document order.
    pub fn find(&self, t: u32) -> Vec<i32> {
        let mut out = Vec::new();
        self.walk(self.body, &mut |id, n| {
            if n.tag == t {
                out.push(id)
            }
        });
        out
    }

    /// The node with tag `t` and text `text` under `body`; panics unless there is exactly one.
    pub fn the(&self, t: u32, text: &str) -> i32 {
        let ids: Vec<i32> = self
            .find(t)
            .into_iter()
            .filter(|id| self.nodes[id].text == text)
            .collect();
        assert_eq!(ids.len(), 1, "want one <{t}> {text:?}, found {ids:?}");
        ids[0]
    }

    fn walk(&self, id: i32, f: &mut impl FnMut(i32, &Node)) {
        let n = &self.nodes[&id];
        if id != self.body {
            f(id, n);
        }
        for c in &n.children {
            self.walk(*c, f);
        }
    }

    /// The user edits a `textarea`: its value becomes `units` (a JS string, UTF-16), with
    /// newlines normalized as a browser does.
    pub fn type_into(&mut self, node: i32, units: &[u16]) {
        let n = self.nodes.get_mut(&node).expect("type_into: no such node");
        assert_eq!(n.tag, tag::TEXTAREA, "type_into needs a textarea");
        n.value = normalize_newlines(units);
    }

    /// The children of `body` as markup (`<`, `>` and `&` escaped), for asserting what the page
    /// shows.
    pub fn html(&self) -> String {
        let mut s = String::new();
        for c in &self.nodes[&self.body].children {
            self.html_of(*c, &mut s);
        }
        s
    }

    fn html_of(&self, id: i32, s: &mut String) {
        let n = &self.nodes[&id];
        let t = tag::name(n.tag).unwrap_or("?");
        s.push_str(&format!("<{t}>"));
        if n.tag == tag::TEXTAREA {
            escape(&js_to_utf8(&n.value), s);
        } else {
            escape(&n.text, s);
        }
        for c in &n.children {
            self.html_of(*c, s);
        }
        s.push_str(&format!("</{t}>"));
    }

    /// Handles the program still holds, `body` included.
    pub fn live_nodes(&self) -> usize {
        self.nodes.values().filter(|n| !n.released).count()
    }

    /// Call after a run: every node that is not reachable from `body` had its handle released
    /// (W6: nothing waits for a collector to reclaim a detached node). The error lists every
    /// such node.
    pub fn finish(&self) -> Result<(), String> {
        let mut reachable = HashSet::from([self.body]);
        self.walk(self.body, &mut |id, _| {
            reachable.insert(id);
        });
        let mut leaked: Vec<i32> = self
            .nodes
            .iter()
            .filter(|(id, n)| !reachable.contains(id) && !n.released)
            .map(|(id, _)| *id)
            .collect();
        if leaked.is_empty() {
            return Ok(());
        }
        leaked.sort();
        Err(format!(
            "{} node(s) are detached and their handles never released (W6): {leaked:?}",
            leaked.len()
        ))
    }

    fn detach(&mut self, id: i32) -> Result<(), String> {
        if let Some(p) = self.node(id)?.parent {
            self.nodes
                .get_mut(&p)
                .unwrap()
                .children
                .retain(|c| *c != id);
        }
        self.node_mut(id)?.parent = None;
        Ok(())
    }

    /// Whether `a` is `n` or one of its ancestors.
    fn is_ancestor(&self, a: i32, n: i32) -> bool {
        let mut x = Some(n);
        while let Some(i) = x {
            if i == a {
                return true;
            }
            x = self.nodes[&i].parent;
        }
        false
    }

    fn read_text(mem: &Memory, p: &Val, n: u64) -> Result<String, String> {
        let mut bytes = Vec::with_capacity(n as usize);
        for k in 0..n {
            bytes.push(int(&mem.read(p, k)?)? as u8);
        }
        String::from_utf8(bytes)
            .map_err(|e| format!("text from the program is not valid UTF-8: {e}"))
    }
}

impl Host for WebHost {
    fn call(&mut self, name: &str, args: &[Val], mem: &mut Memory) -> Result<Ext, String> {
        self.calls += 1;
        let unit = Ok(Ext::Ret(Val::Unit));
        match (name, args) {
            ("dom_body", []) => {
                self.node(self.body)?;
                self.trace.push(format!("body {}", self.body));
                Ok(Ext::Ret(i32v(self.body)))
            }
            ("dom_create", [t]) => {
                let t = int(t)? as u32;
                let tn = tag::name(t).ok_or(format!("dom_create: unknown tag {t}"))?;
                let id = self.next_id;
                self.next_id += 1;
                self.nodes.insert(id, Node::new(t));
                self.trace.push(format!("create {id} {tn}"));
                Ok(Ext::Ret(i32v(id)))
            }
            ("dom_append", [p, c]) => {
                let (p, c) = (handle(p)?, handle(c)?);
                self.node(p)?;
                self.node(c)?;
                if self.is_ancestor(c, p) {
                    return Err(format!(
                        "dom_append: {c} is {p} or one of its ancestors (HierarchyRequestError)"
                    ));
                }
                self.detach(c)?;
                self.node_mut(p)?.children.push(c);
                self.node_mut(c)?.parent = Some(p);
                self.trace.push(format!("append {p} {c}"));
                unit
            }
            ("dom_replace", [old, new]) => {
                let (old, new) = (handle(old)?, handle(new)?);
                self.node(new)?;
                let p = self
                    .node(old)?
                    .parent
                    .ok_or(format!("dom_replace: node {old} is not attached"))?;
                if self.is_ancestor(new, old) {
                    return Err(format!(
                        "dom_replace: {new} is {old} or one of its ancestors (HierarchyRequestError)"
                    ));
                }
                self.detach(new)?;
                let kids = &mut self.nodes.get_mut(&p).unwrap().children;
                let i = kids.iter().position(|c| *c == old).unwrap();
                kids[i] = new;
                self.node_mut(old)?.parent = None;
                self.node_mut(new)?.parent = Some(p);
                self.trace.push(format!("replace {old} {new}"));
                unit
            }
            ("dom_remove", [n]) => {
                let n = handle(n)?;
                if n == self.body {
                    return Err("dom_remove: cannot remove body".into());
                }
                self.detach(n)?;
                self.trace.push(format!("remove {n}"));
                unit
            }
            ("dom_release", [n]) => {
                let n = handle(n)?;
                if n == self.body {
                    return Err("dom_release: body is not the program's to release".into());
                }
                self.node_mut(n)?.released = true;
                self.trace.push(format!("release {n}"));
                unit
            }
            ("dom_set_text", [n, p, len]) => {
                let n = handle(n)?;
                let s = Self::read_text(mem, p, int(len)?)?;
                let node = self.node_mut(n)?;
                let kids = std::mem::take(&mut node.children);
                node.text = s.clone();
                for c in kids {
                    self.nodes.get_mut(&c).unwrap().parent = None;
                }
                self.trace.push(format!("text {n} {s:?}"));
                unit
            }
            ("dom_listen", [n, k]) => {
                let n = handle(n)?;
                let k = int(k)? as u32;
                let kn = ev::name(k).ok_or(format!("dom_listen: unknown event kind {k}"))?;
                let node = self.node_mut(n)?;
                if node.listeners.contains(&k) {
                    return Err(format!("dom_listen: node {n} already listens for {kn}"));
                }
                node.listeners.push(k);
                self.trace.push(format!("listen {n} {kn}"));
                unit
            }
            ("dom_get_value", [n, p, cap]) => {
                let n = handle(n)?;
                let node = self.node(n)?;
                if node.tag != tag::TEXTAREA {
                    return Err(format!("dom_get_value: node {n} is not a textarea"));
                }
                let s = js_to_utf8(&node.value);
                let len = s.len() as u64;
                if len <= int(cap)? {
                    for (k, b) in s.bytes().enumerate() {
                        let byte = Val::Int {
                            v: b as u64,
                            signed: false,
                            bits: 8,
                        };
                        mem.write(p, k as u64, byte)?;
                    }
                }
                self.trace.push(format!("value? {n} {len}"));
                Ok(Ext::Ret(u32v(len as u32)))
            }
            ("dom_set_value", [n, p, len]) => {
                let n = handle(n)?;
                let s = Self::read_text(mem, p, int(len)?)?;
                let node = self.node_mut(n)?;
                if node.tag != tag::TEXTAREA {
                    return Err(format!("dom_set_value: node {n} is not a textarea"));
                }
                node.value = normalize_newlines(&s.encode_utf16().collect::<Vec<_>>());
                self.trace.push(format!("value {n} {s:?}"));
                unit
            }
            _ => Err(format!(
                "host.web has no import `{name}` taking {} argument(s)",
                args.len()
            )),
        }
    }

    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }

    fn mmio_write(&mut self, _addr: u64, _value: u64) {}
}

/// Deliver event `kind` on `node` the way the shim's listener does: call the export
/// `on_event(node, kind)`. Only an event the program listens for may be delivered.
pub fn dispatch(vm: &mut Machine<'_, WebHost>, node: i32, kind: u32) -> Result<(), Diag> {
    if !vm.host.listening(node, kind) {
        return Err(Diag::new(
            "host",
            0,
            format!("node {node} has no listener for event kind {kind}"),
        ));
    }
    let kn = ev::name(kind).unwrap_or("?");
    vm.host.trace.push(format!("event {node} {kn}"));
    match vm.call_export("on_event", vec![i32v(node), u32v(kind)])? {
        Outcome::Returned(Val::Unit) => Ok(()),
        other => Err(Diag::new(
            "host",
            0,
            format!("on_event must return nothing, got {other:?}"),
        )),
    }
}
