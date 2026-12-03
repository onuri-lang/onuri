//! Web L2 litmus (domains/web/VALUES.md), stage 0: the live preview on `host.web`.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::Module;
use onuri_interp::web::{WebHost, dispatch, ev, tag};

const L2: &str = include_str!("../../litmus/web/l2-preview.onu");

fn module(src: &str) -> Module {
    let m = compile_with(src, Candidate::A).unwrap();
    check(&m).unwrap();
    m
}

struct Page<'m> {
    vm: Machine<'m, WebHost>,
    editor: i32,
    clear: i32,
}

impl<'m> Page<'m> {
    fn open(m: &'m Module) -> Self {
        let mut vm = Machine::new(m, WebHost::new()).unwrap();
        // W1: every export call returns within a step budget.
        vm.step_limit = Some(2_000_000);
        // W2: nothing runs before the first export call.
        assert_eq!(vm.host.calls, 0);
        assert_eq!(
            vm.call_export("init", vec![]).unwrap(),
            Outcome::Returned(Val::Unit)
        );
        let editor = vm.host.find(tag::TEXTAREA)[0];
        let clear = vm.host.the(tag::BUTTON, "지우기");
        Page { vm, editor, clear }
    }

    /// The user makes the editor's value `units` (a JS string), then the input event fires.
    /// Returns the trace lines this event added.
    fn type_units(&mut self, units: &[u16]) -> Vec<String> {
        self.vm.host.type_into(self.editor, units);
        self.event(self.editor, ev::INPUT)
    }

    fn type_str(&mut self, s: &str) -> Vec<String> {
        self.type_units(&s.encode_utf16().collect::<Vec<_>>())
    }

    fn event(&mut self, node: i32, kind: u32) -> Vec<String> {
        let n = self.vm.host.trace.len();
        dispatch(&mut self.vm, node, kind).unwrap();
        // W6: the blocks `Vec` of the event is freed before `on_event` returns; the only heap
        // left is what the global `Vec`s hold on purpose (`heap_held_by_globals`).
        assert_eq!(self.vm.heap_live_slots(), self.vm.heap_held_by_globals());
        self.vm.host.trace[n..].to_vec()
    }

    /// Markup of the status line and the preview (the editor and the button never change).
    fn shown(&self) -> String {
        let html = self.vm.host.html();
        let start = html.find("<span>").unwrap();
        html[start..].to_string()
    }
}

#[test]
fn l2_trace() {
    let m = module(L2);
    let mut p = Page::open(&m);
    assert_eq!(
        p.vm.host.trace,
        [
            "body 1",
            "create 2 textarea",
            "listen 2 input",
            "append 1 2",
            "create 3 button",
            "text 3 \"지우기\"",
            "listen 3 click",
            "append 1 3",
            "create 4 span",
            "append 1 4",
            "create 5 div",
            "append 1 5",
            "value? 2 0",
            "text 4 \"단어 0 · 글자 0\"",
        ]
    );

    // Three blocks appear.
    assert_eq!(
        p.type_str("# 제목\n안녕 세계\n- 하나"),
        [
            "event 2 input",
            "value? 2 31",
            "text 4 \"단어 6 · 글자 15\"",
            "create 6 h1",
            "text 6 \"제목\"",
            "append 5 6",
            "create 7 p",
            "text 7 \"안녕 세계\"",
            "append 5 7",
            "create 8 li",
            "text 8 \"하나\"",
            "append 5 8",
        ]
    );
    assert_eq!(
        p.shown(),
        "<span>단어 6 · 글자 15</span><div><h1>제목</h1><p>안녕 세계</p><li>하나</li></div>"
    );

    // Only the changed block's text is set; the list item moved in the text but shows the
    // same bytes, so it gets no call.
    assert_eq!(
        p.type_str("# 제목\n안녕 온누리\n- 하나"),
        [
            "event 2 input",
            "value? 2 34",
            "text 4 \"단어 6 · 글자 16\"",
            "text 7 \"안녕 온누리\"",
        ]
    );

    // A changed kind replaces the node.
    assert_eq!(
        p.type_str("# 제목\n- 안녕 온누리\n- 하나"),
        [
            "event 2 input",
            "value? 2 36",
            "text 4 \"단어 7 · 글자 18\"",
            "create 9 li",
            "text 9 \"안녕 온누리\"",
            "replace 7 9",
            "release 7",
        ]
    );

    // Blocks past the end are removed; blank lines make no block.
    assert_eq!(
        p.type_str("# 제목\n\n  \n"),
        [
            "event 2 input",
            "value? 2 13",
            "text 4 \"단어 2 · 글자 9\"",
            "remove 9",
            "release 9",
            "remove 8",
            "release 8",
        ]
    );
    assert_eq!(
        p.shown(),
        "<span>단어 2 · 글자 9</span><div><h1>제목</h1></div>"
    );

    // The clear button empties the editor and the preview.
    let clear = p.clear;
    assert_eq!(
        p.event(clear, ev::CLICK),
        [
            "event 3 click",
            "value 2 \"\"",
            "value? 2 0",
            "text 4 \"단어 0 · 글자 0\"",
            "remove 6",
            "release 6",
        ]
    );
    assert_eq!(p.shown(), "<span>단어 0 · 글자 0</span><div></div>");
    p.vm.host.finish().unwrap();
    // W6: heap use is explicit and per event (the blocks `Vec`); nothing runs on its own.
    assert!(p.vm.stats.heap_ops > 0);
    assert_eq!(p.vm.stats.runtime_steps, 0);
}

/// The A5 corpus of Android VALUES (precomposed and conjoining Hangul, non-BMP), plus an IME
/// composition sequence: each step's text comes back unchanged in the preview (W4 on the
/// interpreter: JS string → UTF-8 → DOM text).
#[test]
fn text_round_trip() {
    let m = module(L2);
    let mut p = Page::open(&m);
    let corpus = [
        "한글",
        "\u{FEFF}한글",
        "\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}",
        "😀 𝄞 𠀀",
        "e\u{301} ñ Ω",
        "ㅎ",
        "하",
        "한",
        "한ㄱ",
        "한그",
        "한글",
    ];
    for s in corpus {
        p.type_str(&format!("- {s}"));
        let li = p.vm.host.find(tag::LI);
        assert_eq!(li.len(), 1);
        assert_eq!(
            p.shown().split("<li>").nth(1).unwrap(),
            format!("{s}</li></div>")
        );
    }
    // Scalars, not UTF-16 units: "😀 𝄞 𠀀" is 5 scalars but 8 units in JS.
    p.type_str("😀 𝄞 𠀀");
    assert!(p.shown().starts_with("<span>단어 3 · 글자 5</span>"));
    p.vm.host.finish().unwrap();
}

/// Interim rule until the boundary types RFC: a lone surrogate arrives as U+FFFD, as
/// `TextEncoder.encodeInto` gives it (W4).
#[test]
fn lone_surrogates_become_replacement_characters() {
    let m = module(L2);
    let mut p = Page::open(&m);
    let trace = p.type_units(&[0x41, 0xD800, 0x42, 0x20, 0xDC00]);
    assert_eq!(trace[1], "value? 2 9");
    assert_eq!(
        p.shown(),
        "<span>단어 2 · 글자 5</span><div><p>A\u{FFFD}B \u{FFFD}</p></div>"
    );
}

#[test]
fn more_lone_surrogate_cases() {
    let m = module(L2);
    let mut p = Page::open(&m);
    let cases: [(&[u16], &str); 4] = [
        // A trailing high surrogate.
        (&[0x41, 0xD800], "A\u{FFFD}"),
        // Low before high: two lone surrogates, not a pair.
        (&[0xDC00, 0xD800], "\u{FFFD}\u{FFFD}"),
        // A lone high surrogate, then a valid pair.
        (&[0xD800, 0xD800, 0xDC00], "\u{FFFD}\u{10000}"),
        // A valid pair alone is one scalar.
        (&[0xD83D, 0xDE00], "😀"),
    ];
    for (units, want) in cases {
        p.type_units(units);
        let n = want.chars().count();
        assert_eq!(
            p.shown(),
            format!("<span>단어 1 · 글자 {n}</span><div><p>{want}</p></div>")
        );
    }
    p.vm.host.finish().unwrap();
}

#[test]
fn newlines_are_normalized_like_a_textarea() {
    // CRLF and a lone CR reach the program as LF, so L2 needs no CR handling.
    let m = module(L2);
    let mut p = Page::open(&m);
    let trace = p.type_str("# a\r\nb\rc\r");
    assert_eq!(trace[1], "value? 2 8");
    assert_eq!(
        p.shown(),
        "<span>단어 4 · 글자 8</span><div><h1>a</h1><p>b</p><p>c</p></div>"
    );
}

#[test]
fn markup_in_text_stays_text() {
    // W9: text reaches the DOM as text; `html()` escapes it.
    let m = module(L2);
    let mut p = Page::open(&m);
    p.type_str("- <b>x</b> & y");
    assert!(
        p.shown()
            .ends_with("<div><li>&lt;b&gt;x&lt;/b&gt; &amp; y</li></div>")
    );
    assert!(p.vm.host.find(tag::LI).len() == 1);
}

#[test]
fn a_handle_never_released_is_caught() {
    // W6: a program that removes blocks but never drops their handles leaks them.
    let leaky = L2.replace(
        "fn release_elem(e: Elem) { dom_release(e.id); }",
        "fn release_elem(e: Elem) { }",
    );
    assert_ne!(leaky, L2);
    let m = module(&leaky);
    let mut p = Page::open(&m);
    p.type_str("a\nb\nc");
    p.type_str("- a");
    let e = p.vm.host.finish().unwrap_err();
    assert!(e.contains("W6") && e.contains("[6, 7, 8]"), "{e}");
}

#[test]
fn too_long_input_keeps_the_preview() {
    let m = module(L2);
    let mut p = Page::open(&m);
    p.type_str("- 하나");
    let long = "가".repeat(683); // 2049 bytes
    let trace = p.type_str(&long);
    assert_eq!(
        trace,
        [
            "event 2 input",
            "value? 2 2049",
            "text 4 \"너무 깁니다 (최대 2048바이트)\"",
        ]
    );
    assert!(p.shown().ends_with("<div><li>하나</li></div>"));
    // 2048 bytes still fit.
    let fits = format!("{}ab", "가".repeat(682));
    p.type_str(&fits);
    assert!(
        p.shown()
            .starts_with("<span>단어 1 · 글자 684</span><div><p>")
    );
    p.vm.host.finish().unwrap();
}

#[test]
fn more_than_64_blocks_all_show() {
    // The blocks on screen live in a global `Vec` (RFC-0012 §4.7.1), so the 64-block limit
    // of the fixed arrays is gone.
    let m = module(L2);
    let mut p = Page::open(&m);
    let text: String = (0..70).map(|i| format!("- {i}\n")).collect();
    p.type_str(&text);
    assert_eq!(p.vm.host.find(tag::LI).len(), 70);
    p.type_str("x");
    assert_eq!(p.vm.host.find(tag::LI).len(), 0);
    assert_eq!(p.vm.host.find(tag::P).len(), 1);
    // body, textarea, button, span, div and one paragraph: every removed node is gone.
    assert_eq!(p.vm.host.live_nodes(), 6);
    p.vm.host.finish().unwrap();
}

#[test]
fn global_heap_does_not_grow_across_identical_events() {
    // W6 with state in globals (RFC-0012 §7): repeating the same events keeps the heap the
    // globals hold the same size, and nothing else stays live.
    let m = module(L2);
    let mut p = Page::open(&m);
    assert_eq!(
        p.vm.heap_held_by_globals(),
        0,
        "the globals start as static data"
    );
    let mut held = Vec::new();
    for _ in 0..4 {
        p.type_str("# a\nb\n- c");
        p.type_str("# a\n- b");
        held.push(p.vm.heap_held_by_globals());
    }
    assert!(held[0] > 0, "{held:?}");
    assert!(held.windows(2).all(|w| w[0] == w[1]), "{held:?}");
    assert_eq!(p.vm.heap_live_slots(), p.vm.heap_held_by_globals());
    p.vm.host.finish().unwrap();
}

#[test]
fn deterministic() {
    // W7: the same events give the same trace and the same counters.
    let m = module(L2);
    let run = || {
        let mut p = Page::open(&m);
        p.type_str("# a\nb\n- c");
        p.type_str("# a\n- b");
        let clear = p.clear;
        p.event(clear, ev::CLICK);
        (p.vm.host.trace.clone(), p.vm.stats.clone())
    };
    assert_eq!(run(), run());
}

#[test]
fn a_node_left_detached_is_caught() {
    // A program that creates a block but never attaches it leaves a node that only a garbage
    // collector could reclaim (W6).
    let leaky = L2.replace(
        "            } else {\n                dom_append(PREVIEW, node);\n                NODES.push(node);\n            }",
        "            } else {\n                NODES.push(node);\n            }",
    );
    assert_ne!(leaky, L2);
    let m = module(&leaky);
    let mut p = Page::open(&m);
    p.type_str("x");
    let e = p.vm.host.finish().unwrap_err();
    assert!(e.contains("W6"), "{e}");
}
