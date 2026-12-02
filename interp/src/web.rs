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
//! - `@dom_replace(i32 old, i32 new)`: `old.replaceWith(new)`; `old` and its subtree are discarded
//! - `@dom_remove(i32 node)`: `node.remove()`; the node and its subtree are discarded
//! - `@dom_set_text(i32 node, ptr<u8> p, u32 n)`: `node.textContent = <UTF-8 bytes p[0..n]>`
//! - `@dom_listen(i32 node, u32 kind)`: `node.addEventListener(kind, () => on_event(node, kind))`
//! - `@dom_get_value(i32 node, ptr<u8> p, u32 cap) -> u32`: the UTF-8 length of `node.value`;
//!   the bytes are written to `p` only when they fit in `cap`
//! - `@dom_set_value(i32 node, ptr<u8> p, u32 n)`: `node.value = <UTF-8 bytes p[0..n]>`
//!
//! Text crosses as UTF-8 in program memory. Going out, the bytes must be valid UTF-8 (the
//! program can only hand out what it holds as `&str`); invalid bytes are an error here.
//! Coming in, a JS string is UTF-16 and may hold lone surrogates: the host converts it as
//! `TextEncoder.encodeInto` does, each lone surrogate becoming U+FFFD. That is the interim rule
//! until the boundary types RFC decides lone surrogates (ADR-0010 criterion 2d).

use std::collections::HashMap;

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
}

/// The simulated DOM and a trace of every call the program made into it.
pub struct WebHost {
    nodes: HashMap<i32, Node>,
    next_id: i32,
    body: i32,
    /// One line per import call and per dispatched event, in order (see the tests for the form).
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

/// What `TextEncoder.encodeInto` gives for a JS string: lone surrogates become U+FFFD.
pub fn js_to_utf8(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

impl WebHost {
    pub fn new() -> Self {
        let body = 1;
        let mut nodes = HashMap::new();
        nodes.insert(
            body,
            Node {
                tag: tag::DIV,
                text: String::new(),
                value: Vec::new(),
                parent: None,
                children: Vec::new(),
                listeners: Vec::new(),
            },
        );
        WebHost {
            nodes,
            next_id: body + 1,
            body,
            trace: Vec::new(),
            calls: 0,
        }
    }

    fn node(&self, id: i32) -> Result<&Node, String> {
        self.nodes
            .get(&id)
            .ok_or_else(|| format!("node {id} does not exist (never created, or discarded)"))
    }

    fn node_mut(&mut self, id: i32) -> Result<&mut Node, String> {
        self.nodes
            .get_mut(&id)
            .ok_or_else(|| format!("node {id} does not exist (never created, or discarded)"))
    }

    /// Whether `node` has a listener for `kind`.
    pub fn listening(&self, node: i32, kind: u32) -> bool {
        self.nodes
            .get(&node)
            .is_some_and(|n| n.listeners.contains(&kind))
    }

    /// Live nodes with tag `t` attached under `body`, in document order.
    pub fn find(&self, t: u32) -> Vec<i32> {
        let mut out = Vec::new();
        self.walk(self.body, &mut |id, n| {
            if n.tag == t {
                out.push(id)
            }
        });
        out
    }

    /// The live node with tag `t` and text `text` under `body`; panics unless there is exactly one.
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

    /// The user edits a `textarea`: its value becomes `units` (a JS string, UTF-16).
    pub fn type_into(&mut self, node: i32, units: &[u16]) {
        let n = self.nodes.get_mut(&node).expect("type_into: no such node");
        assert_eq!(n.tag, tag::TEXTAREA, "type_into needs a textarea");
        n.value = units.to_vec();
    }

    /// The children of `body` as markup, for asserting what the page shows.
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
            s.push_str(&js_to_utf8(&n.value));
        } else {
            s.push_str(&n.text);
        }
        for c in &n.children {
            self.html_of(*c, s);
        }
        s.push_str(&format!("</{t}>"));
    }

    /// Nodes alive in total, `body` included.
    pub fn live_nodes(&self) -> usize {
        self.nodes.len()
    }

    /// Call after a run: every live node is attached under `body` (W6: nothing waits for a
    /// garbage collector to reclaim a detached node), and every listener sits on such a node.
    pub fn finish(&self) -> Result<(), String> {
        let mut attached = 1;
        self.walk(self.body, &mut |_, _| attached += 1);
        if attached != self.nodes.len() {
            let mut loose: Vec<i32> = self
                .nodes
                .iter()
                .filter(|(id, n)| **id != self.body && n.parent.is_none())
                .map(|(id, _)| *id)
                .collect();
            loose.sort();
            return Err(format!(
                "{} node(s) are alive but not attached (W6): {loose:?}",
                self.nodes.len() - attached
            ));
        }
        Ok(())
    }

    fn detach(&mut self, id: i32) -> Result<(), String> {
        if let Some(p) = self.node(id)?.parent {
            self.node_mut(p)?.children.retain(|c| *c != id);
        }
        self.node_mut(id)?.parent = None;
        Ok(())
    }

    /// Drop `id` and its subtree (with their listeners).
    fn discard(&mut self, id: i32) -> Result<(), String> {
        self.detach(id)?;
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            let node = self.nodes.remove(&n).ok_or("discarding a missing node")?;
            stack.extend(node.children);
        }
        Ok(())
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
            ("dom_body", []) => Ok(Ext::Ret(i32v(self.body))),
            ("dom_create", [t]) => {
                let t = int(t)? as u32;
                let tn = tag::name(t).ok_or(format!("dom_create: unknown tag {t}"))?;
                let id = self.next_id;
                self.next_id += 1;
                self.nodes.insert(
                    id,
                    Node {
                        tag: t,
                        text: String::new(),
                        value: Vec::new(),
                        parent: None,
                        children: Vec::new(),
                        listeners: Vec::new(),
                    },
                );
                self.trace.push(format!("create {id} {tn}"));
                Ok(Ext::Ret(i32v(id)))
            }
            ("dom_append", [p, c]) => {
                let (p, c) = (handle(p)?, handle(c)?);
                self.node(p)?;
                // An ancestor cannot become its own child (DOM HierarchyRequestError).
                let mut a = Some(p);
                while let Some(x) = a {
                    if x == c {
                        return Err(format!("dom_append: {c} is {p} or one of its ancestors"));
                    }
                    a = self.node(x)?.parent;
                }
                self.detach(c)?;
                self.node_mut(p)?.children.push(c);
                self.node_mut(c)?.parent = Some(p);
                self.trace.push(format!("append {p} {c}"));
                unit
            }
            ("dom_replace", [old, new]) => {
                let (old, new) = (handle(old)?, handle(new)?);
                let p = self
                    .node(old)?
                    .parent
                    .ok_or(format!("dom_replace: node {old} is not attached"))?;
                if self.node(new)?.parent.is_some() {
                    return Err(format!("dom_replace: node {new} is already attached"));
                }
                let kids = &mut self.node_mut(p)?.children;
                let i = kids.iter().position(|c| *c == old).unwrap();
                kids[i] = new;
                self.node_mut(old)?.parent = None;
                self.node_mut(new)?.parent = Some(p);
                self.discard(old)?;
                self.trace.push(format!("replace {old} {new}"));
                unit
            }
            ("dom_remove", [n]) => {
                let n = handle(n)?;
                if n == self.body {
                    return Err("dom_remove: cannot remove body".into());
                }
                self.discard(n)?;
                self.trace.push(format!("remove {n}"));
                unit
            }
            ("dom_set_text", [n, p, len]) => {
                let n = handle(n)?;
                let s = Self::read_text(mem, p, int(len)?)?;
                self.node_mut(n)?.text = s.clone();
                self.trace.push(format!("text {n} {s:?}"));
                unit
            }
            ("dom_listen", [n, k]) => {
                let n = handle(n)?;
                let k = int(k)? as u32;
                let kn = ev::name(k).ok_or(format!("dom_listen: unknown event kind {k}"))?;
                let node = self.node_mut(n)?;
                if !node.listeners.contains(&k) {
                    node.listeners.push(k);
                }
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
                node.value = s.encode_utf16().collect();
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
