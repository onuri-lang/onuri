//! Text format parser for `.oir` files (spec/ir-v0.md section 2).

use crate::Diag;
use crate::ir::*;

type R<T> = Result<T, Diag>;

fn err(line: usize, msg: impl Into<String>) -> Diag {
    Diag::new("parse", line, msg)
}

/// Split on `sep` at nesting depth 0 of `<>`, `()` and `[]`. The `>` of an arrow `->` (in a
/// `fnptr` type) is not a bracket.
fn split_top(s: &str, sep: char) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0i32);
    let mut prev = ' ';
    for c in s.chars() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' if prev == '-' => {}
            '>' | ')' | ']' => depth -= 1,
            _ => {}
        }
        prev = c;
        if c == sep && depth == 0 {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// Splits at the first `->` at nesting depth 0, so a `fnptr<(T) -> U>` parameter type does not
/// end a signature early.
fn split_arrow(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let b = s.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'-' if depth == 0 && b.get(i + 1) == Some(&b'>') => {
                return Some((&s[..i], &s[i + 2..]));
            }
            b'>' if i > 0 && b[i - 1] == b'-' => {}
            b'<' | b'(' | b'[' => depth += 1,
            b'>' | b')' | b']' => depth -= 1,
            _ => {}
        }
    }
    None
}

pub fn ty(s: &str, line: usize) -> R<Ty> {
    let s = s.trim();
    if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        let (t, n) = inner
            .rsplit_once(';')
            .ok_or_else(|| err(line, format!("array type needs `[T; N]`: {s}")))?;
        let n = n
            .trim()
            .parse::<u64>()
            .map_err(|_| err(line, format!("bad array length in {s}")))?;
        return Ok(Ty::Array(Box::new(ty(t, line)?), n));
    }
    if let Some(inner) = s.strip_prefix("fnptr<").and_then(|r| r.strip_suffix('>')) {
        // `fnptr<(P, …) -> R>`, then `cap(no_heap)` and/or `cap(ui_thread)` in that order
        // (RFC-0011 section 7).
        let parts = split_top(inner, ',');
        let bad = || {
            err(
                line,
                format!("function pointer type needs `fnptr<(T, …) -> R>`: {s}"),
            )
        };
        let caps: Vec<&str> = parts[1..].iter().map(String::as_str).collect();
        let (no_heap, ui_thread) = match caps[..] {
            [] => (false, false),
            ["cap(no_heap)"] => (true, false),
            ["cap(ui_thread)"] => (false, true),
            ["cap(no_heap)", "cap(ui_thread)"] => (true, true),
            _ => return Err(bad()),
        };
        let (ps, ret) = split_arrow(&parts[0]).ok_or_else(bad)?;
        let ps = ps
            .trim()
            .strip_prefix('(')
            .and_then(|p| p.strip_suffix(')'))
            .ok_or_else(bad)?;
        return Ok(Ty::FnPtr(Box::new(FnSig {
            params: split_top(ps, ',')
                .iter()
                .map(|t| ty(t, line))
                .collect::<R<_>>()?,
            ret: ty(ret, line)?,
            no_heap,
            ui_thread,
            src: Default::default(),
        })));
    }
    if let Some(inner) = s.strip_prefix("ptr<").and_then(|r| r.strip_suffix('>')) {
        let parts = split_top(inner, ',');
        if parts.len() != 2 {
            return Err(err(
                line,
                format!("pointer type needs `ptr<T, space>`: {s}"),
            ));
        }
        let (volatile, pointee) = match parts[0].strip_prefix("volatile ") {
            Some(p) => (true, p),
            None => (false, parts[0].as_str()),
        };
        let space = match parts[1].as_str() {
            "private" => Space::Private,
            "global" => Space::Global,
            "shared" => Space::Shared,
            "host" => Space::Host,
            other => return Err(err(line, format!("unknown address space `{other}`"))),
        };
        return Ok(Ty::Ptr {
            volatile,
            pointee: Box::new(ty(pointee, line)?),
            space,
        });
    }
    Ok(match s {
        "bool" => Ty::Bool,
        "unit" => Ty::Unit,
        "f32" => Ty::Float { bits: 32 },
        "f64" => Ty::Float { bits: 64 },
        _ => {
            let (signed, rest) = match s.as_bytes().first() {
                Some(b'i') => (true, &s[1..]),
                Some(b'u') => (false, &s[1..]),
                _ => return Err(err(line, format!("unknown type `{s}`"))),
            };
            match rest {
                "8" | "16" | "32" | "64" => Ty::Int {
                    signed,
                    bits: rest.parse().unwrap(),
                },
                _ => return Err(err(line, format!("unknown type `{s}`"))),
            }
        }
    })
}

fn lit(s: &str, line: usize) -> R<Lit> {
    let s = s.trim();
    match s {
        "true" => return Ok(Lit::Bool(true)),
        "false" => return Ok(Lit::Bool(false)),
        _ => {}
    }
    // Anything that is not an integer but parses as a float (`0.1`, `1e40`, `NaN`, `-inf`).
    if !s.contains("0x")
        && s.parse::<i128>().is_err()
        && let (Ok(d), Ok(f)) = (s.parse::<f64>(), s.parse::<f32>())
    {
        return Ok(Lit::Float(d, f));
    }
    let (neg, body) = match s.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, s),
    };
    let v = match body.strip_prefix("0x") {
        Some(h) => i128::from_str_radix(h, 16),
        None => body.parse::<i128>(),
    }
    .map_err(|_| err(line, format!("bad literal `{s}`")))?;
    Ok(Lit::Int(if neg { -v } else { v }))
}

fn value(s: &str, line: usize) -> R<String> {
    let s = s.trim();
    if s.starts_with('%') && s.len() > 1 {
        Ok(s.to_string())
    } else {
        Err(err(line, format!("expected a value like `%x`, got `{s}`")))
    }
}

/// `b"…"` in IR text: printable ASCII other than `" \\ ; [ ]` as is (so comments and array types
/// still parse), any byte as `\\xNN`.
fn byte_string(s: &str, line: usize) -> R<Vec<u8>> {
    let bad = || {
        err(
            line,
            format!(
                "expected a byte string like `b\"ab\\x00\"`, got `{}`",
                s.trim()
            ),
        )
    };
    let body = s
        .trim()
        .strip_prefix("b\"")
        .and_then(|b| b.strip_suffix('"'))
        .ok_or_else(bad)?;
    let mut out = Vec::new();
    let mut it = body.bytes();
    while let Some(c) = it.next() {
        match c {
            b'\\' => {
                let (Some(b'x'), Some(h), Some(l)) = (it.next(), it.next(), it.next()) else {
                    return Err(bad());
                };
                let hex = [h, l];
                let v = std::str::from_utf8(&hex)
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                    .ok_or_else(bad)?;
                out.push(v);
            }
            b'"' | b';' | b'[' | b']' => return Err(bad()),
            0x20..=0x7E => out.push(c),
            _ => return Err(bad()),
        }
    }
    Ok(out)
}

fn global_name(s: &str, line: usize) -> R<String> {
    let s = s.trim();
    if s.starts_with('@') && s.len() > 1 {
        Ok(s.to_string())
    } else {
        Err(err(line, format!("expected a name like `@f`, got `{s}`")))
    }
}

/// `@f(%a, %b)` -> ("@f", ["%a", "%b"])
fn callee(s: &str, line: usize) -> R<(String, Vec<String>)> {
    let s = s.trim();
    let open = s
        .find('(')
        .ok_or_else(|| err(line, "call needs `@f(args)`"))?;
    let args_s = s[open + 1..]
        .strip_suffix(')')
        .ok_or_else(|| err(line, "missing `)`"))?;
    let args = split_top(args_s, ',')
        .iter()
        .map(|a| value(a, line))
        .collect::<R<_>>()?;
    Ok((global_name(&s[..open], line)?, args))
}

/// `^label(%a, %b)` or `^label`
fn target(s: &str, line: usize) -> R<(String, Vec<String>)> {
    let s = s.trim();
    let name_end = s.find('(').unwrap_or(s.len());
    let label = s[..name_end]
        .strip_prefix('^')
        .ok_or_else(|| err(line, format!("expected a block like `^b`, got `{s}`")))?
        .to_string();
    let args = if name_end < s.len() {
        let inner = s[name_end + 1..]
            .strip_suffix(')')
            .ok_or_else(|| err(line, "missing `)`"))?;
        split_top(inner, ',')
            .iter()
            .map(|a| value(a, line))
            .collect::<R<_>>()?
    } else {
        Vec::new()
    };
    Ok((label, args))
}

/// `%a: T, %b: T`
fn params(s: &str, line: usize) -> R<Vec<(String, Ty)>> {
    split_top(s, ',')
        .iter()
        .map(|p| {
            let (n, t) = p
                .split_once(':')
                .ok_or_else(|| err(line, format!("parameter needs `%x: T`: `{p}`")))?;
            Ok((value(n, line)?, ty(t, line)?))
        })
        .collect()
}

fn args<const N: usize>(rest: &str, line: usize, op: &str) -> R<[String; N]> {
    let parts = split_top(rest, ',');
    parts
        .try_into()
        .map_err(|_| err(line, format!("`{op}` takes {N} operand(s)")))
}

fn check_order_scope(order: &str, scope: &str, line: usize) -> R<()> {
    if !["relaxed", "acquire", "release", "acq_rel", "seq_cst"].contains(&order) {
        return Err(err(line, format!("unknown memory order `{order}`")));
    }
    if !["workgroup", "device", "system"].contains(&scope) {
        return Err(err(line, format!("unknown scope `{scope}`")));
    }
    Ok(())
}

fn op(name: &str, rest: &str, line: usize) -> R<Op> {
    let (base, suffix) = match name.split_once('.') {
        Some((b, s)) => (b, Some(s)),
        None => (name, None),
    };
    let bin = |b: BinOp, ovf: Option<Overflow>| -> R<Op> {
        let [a, c] = args::<2>(rest, line, name)?;
        Ok(Op::Bin(b, ovf, value(&a, line)?, value(&c, line)?))
    };
    let cmp = |c: CmpOp| -> R<Op> {
        let [a, b] = args::<2>(rest, line, name)?;
        Ok(Op::Cmp(c, value(&a, line)?, value(&b, line)?))
    };
    Ok(match (base, suffix) {
        ("const", None) => {
            let (t, l) = rest
                .trim()
                .split_once(' ')
                .ok_or_else(|| err(line, "`const` needs `const T literal`"))?;
            Op::Const(ty(t, line)?, lit(l, line)?)
        }
        ("add" | "sub" | "mul" | "div" | "rem", Some(m)) => {
            let ovf = match m {
                "wrap" => Overflow::Wrap,
                "trap" => Overflow::Trap,
                _ => {
                    return Err(err(
                        line,
                        format!("overflow mode must be `.wrap` or `.trap`: `{name}`"),
                    ));
                }
            };
            let b = match base {
                "add" => BinOp::Add,
                "sub" => BinOp::Sub,
                "div" => BinOp::Div,
                "rem" => BinOp::Rem,
                _ => BinOp::Mul,
            };
            bin(b, Some(ovf))?
        }
        ("add" | "sub" | "mul" | "div" | "rem", None) => {
            return Err(err(
                line,
                format!("`{name}` needs an overflow mode: `{name}.wrap` or `{name}.trap` (E6)"),
            ));
        }
        ("shl", None) => bin(BinOp::Shl, None)?,
        ("shr", None) => bin(BinOp::Shr, None)?,
        ("and", None) => bin(BinOp::And, None)?,
        ("or", None) => bin(BinOp::Or, None)?,
        ("xor", None) => bin(BinOp::Xor, None)?,
        ("not", None) => Op::Not(value(rest, line)?),
        ("fadd" | "fsub" | "fmul" | "fdiv", None) => {
            let [a, b] = args::<2>(rest, line, name)?;
            let f = match base {
                "fadd" => FOp::Add,
                "fsub" => FOp::Sub,
                "fmul" => FOp::Mul,
                _ => FOp::Div,
            };
            Op::FBin(f, value(&a, line)?, value(&b, line)?)
        }
        ("fneg", None) => Op::FNeg(value(rest, line)?),
        ("fcvt", Some(t)) => Op::FCvt(ty(t, line)?, value(rest, line)?),
        ("eq", None) => cmp(CmpOp::Eq)?,
        ("ne", None) => cmp(CmpOp::Ne)?,
        ("lt", None) => cmp(CmpOp::Lt)?,
        ("le", None) => cmp(CmpOp::Le)?,
        ("gt", None) => cmp(CmpOp::Gt)?,
        ("ge", None) => cmp(CmpOp::Ge)?,
        ("zext", Some(t)) => Op::Zext(ty(t, line)?, value(rest, line)?),
        ("sext", Some(t)) => Op::Sext(ty(t, line)?, value(rest, line)?),
        ("trunc", Some(t)) => Op::Trunc(ty(t, line)?, value(rest, line)?),
        ("inttoptr", None) => {
            let [a, t] = args::<2>(rest, line, name)?;
            Op::IntToPtr(value(&a, line)?, ty(&t, line)?)
        }
        ("global", Some("addr")) => Op::GlobalAddr(global_name(rest, line)?),
        ("func", Some("addr")) => Op::FuncAddr(global_name(rest, line)?),
        ("field", Some("addr")) => {
            let [p, k] = args::<2>(rest, line, name)?;
            let k = k
                .parse::<u32>()
                .map_err(|_| err(line, format!("bad field index `{k}`")))?;
            Op::FieldAddr(value(&p, line)?, k)
        }
        ("elem", Some("addr")) => {
            let [p, i] = args::<2>(rest, line, name)?;
            Op::ElemAddr(value(&p, line)?, value(&i, line)?)
        }
        ("copy", Some("bytes")) => {
            let [d, s, n] = args::<3>(rest, line, name)?;
            Op::CopyBytes(value(&d, line)?, value(&s, line)?, value(&n, line)?)
        }
        ("stack", Some("alloc")) => Op::StackAlloc(ty(rest, line)?),
        ("heap", Some("alloc")) => {
            // Allocator operand is accepted and ignored in v0.
            let parts = split_top(rest, ',');
            Op::HeapAlloc(ty(parts.first().map(String::as_str).unwrap_or(""), line)?)
        }
        ("heap", Some("alloc_n")) => {
            let parts = split_top(rest, ',');
            let (Some(t), Some(n)) = (parts.first(), parts.get(1)) else {
                return Err(err(
                    line,
                    "heap.alloc_n needs a type and a count: `heap.alloc_n T, %n`",
                ));
            };
            Op::HeapAllocN(ty(t, line)?, value(n, line)?)
        }
        ("heap", Some("try_alloc_n")) => {
            let parts = split_top(rest, ',');
            let (Some(t), Some(n), Some(d)) = (parts.first(), parts.get(1), parts.get(2)) else {
                return Err(err(
                    line,
                    "heap.try_alloc_n needs a type, a count and a destination: `heap.try_alloc_n T, %n, %dst`",
                ));
            };
            Op::HeapTryAllocN(ty(t, line)?, value(n, line)?, value(d, line)?)
        }
        ("heap", Some("free")) => {
            let parts = split_top(rest, ',');
            Op::HeapFree(value(
                parts.first().map(String::as_str).unwrap_or(""),
                line,
            )?)
        }
        ("load", None) => Op::Load(value(rest, line)?),
        ("store", None) => {
            let [p, v] = args::<2>(rest, line, name)?;
            Op::Store(value(&p, line)?, value(&v, line)?)
        }
        ("volatile", Some("load")) => Op::VolatileLoad(value(rest, line)?),
        ("volatile", Some("store")) => {
            let [p, v] = args::<2>(rest, line, name)?;
            Op::VolatileStore(value(&p, line)?, value(&v, line)?)
        }
        ("atomic", Some("load")) => {
            let [p, o, s] = args::<3>(rest, line, name)?;
            check_order_scope(&o, &s, line)?;
            Op::AtomicLoad(value(&p, line)?)
        }
        ("atomic", Some("store")) => {
            let [p, v, o, s] = args::<4>(rest, line, name)?;
            check_order_scope(&o, &s, line)?;
            Op::AtomicStore(value(&p, line)?, value(&v, line)?)
        }
        ("atomic", Some("rmw")) => {
            let Some(("add", rest)) = rest.trim().split_once(' ') else {
                return Err(err(line, "atomic.rmw supports only `add` in v0"));
            };
            let [p, v, order, scope] = args::<4>(rest, line, name)?;
            check_order_scope(&order, &scope, line)?;
            Op::AtomicAdd {
                ptr: value(&p, line)?,
                val: value(&v, line)?,
                order,
                scope,
            }
        }
        ("critical", Some("enter")) => Op::CriticalEnter,
        ("critical", Some("exit")) => Op::CriticalExit,
        ("call", None) => {
            let (f, a) = callee(rest, line)?;
            Op::Call(f, a)
        }
        ("call_extern", None) => {
            let (f, a) = callee(rest, line)?;
            Op::CallExtern(f, a)
        }
        ("call_indirect", None) => {
            // `call_indirect %p(%a, %b)`
            let r = rest.trim();
            let open = r
                .find('(')
                .ok_or_else(|| err(line, "call_indirect needs `%p(args)`"))?;
            let inner = r[open + 1..]
                .strip_suffix(')')
                .ok_or_else(|| err(line, "missing `)`"))?;
            let a = split_top(inner, ',')
                .iter()
                .map(|a| value(a, line))
                .collect::<R<_>>()?;
            Op::CallIndirect(value(&r[..open], line)?, a)
        }
        ("fnptr", Some("null")) => Op::FnPtrNull(ty(rest, line)?),
        ("fnptr", Some("is_null")) => Op::FnPtrIsNull(value(rest, line)?),
        ("gpu", Some("local_id" | "workgroup_id")) => {
            let d = rest
                .trim()
                .parse::<u8>()
                .ok()
                .filter(|d| *d < 2)
                .ok_or_else(|| err(line, "dimension must be 0 or 1"))?;
            if suffix == Some("local_id") {
                Op::GpuLocalId(d)
            } else {
                Op::GpuWorkgroupId(d)
            }
        }
        ("gpu", Some("barrier")) => Op::GpuBarrier,
        ("gpu", Some("shared_alloc")) => Op::GpuSharedAlloc(ty(rest, line)?),
        ("bounds", Some("check")) => {
            let [i, n] = args::<2>(rest, line, name)?;
            Op::BoundsCheck(value(&i, line)?, value(&n, line)?)
        }
        _ => return Err(err(line, format!("unknown instruction `{name}`"))),
    })
}

fn term(name: &str, rest: &str, line: usize) -> R<Option<Term>> {
    Ok(Some(match name {
        "br" => {
            let (l, a) = target(rest, line)?;
            Term::Br(l, a)
        }
        "cond_br" => {
            let [c, t, e] = args::<3>(rest, line, name)?;
            Term::CondBr(value(&c, line)?, target(&t, line)?, target(&e, line)?)
        }
        "switch" => {
            let parts = split_top(rest, ',');
            if parts.len() < 2 {
                return Err(err(line, "`switch` takes a value and a default block"));
            }
            let cases = parts[2..]
                .iter()
                .map(|c| {
                    let (k, t) = c
                        .split_once(':')
                        .ok_or_else(|| err(line, format!("expected `k: ^block`, got `{c}`")))?;
                    match lit(k, line)? {
                        Lit::Int(k) => Ok((k, target(t, line)?)),
                        _ => Err(err(line, format!("switch case `{k}` is not an integer"))),
                    }
                })
                .collect::<R<Vec<_>>>()?;
            Term::Switch(value(&parts[0], line)?, target(&parts[1], line)?, cases)
        }
        "ret" => Term::Ret(if rest.trim().is_empty() {
            None
        } else {
            Some(value(rest, line)?)
        }),
        "trap" if rest.trim().is_empty() || rest.trim() == "0" => Term::Trap(None),
        "trap" => Term::Trap(Some(rest.trim().parse::<u32>().map_err(|_| {
            err(line, format!("trap code `{}` is not a u32", rest.trim()))
        })?)),
        _ => return Ok(None),
    }))
}

fn attr(s: &str, attrs: &mut Attrs, line: usize) -> R<bool> {
    let num = |inner: &str| {
        inner
            .parse::<u32>()
            .map_err(|_| err(line, format!("bad number in `{s}`")))
    };
    match s {
        "cap(no_heap)" => attrs.no_heap = true,
        "cap(gpu)" => attrs.gpu = true,
        "cap(nonblocking)" => attrs.nonblocking = true,
        "cap(ui_thread)" => attrs.ui_thread = true,
        "entry" => attrs.entry = true,
        "handler(kernel)" => attrs.kernel = true,
        _ => {
            if let Some(n) = s
                .strip_prefix("handler(interrupt(")
                .and_then(|r| r.strip_suffix("))"))
            {
                attrs.interrupt = Some(num(n)?);
            } else if let Some(n) = s.strip_prefix("bound(").and_then(|r| r.strip_suffix(')')) {
                attrs.bound = Some(num(n)?);
            } else if let Some(sym) = s
                .strip_prefix("export(\"")
                .and_then(|r| r.strip_suffix("\")"))
            {
                attrs.export = Some(sym.to_string());
            } else if let Some((lib, sym)) = s
                .strip_prefix("import(\"")
                .and_then(|r| r.strip_suffix("\")"))
                .and_then(|r| r.split_once("\", \""))
            {
                attrs.import = Some((lib.to_string(), sym.to_string()));
            } else {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

struct OpenBlock {
    label: String,
    params: Vec<(String, Ty)>,
    insts: Vec<Inst>,
}

pub fn parse(src: &str) -> R<Module> {
    let mut m = Module::default();
    let mut attrs = Attrs::default();
    let mut header = false;
    let mut func: Option<Func> = None;
    let mut block: Option<OpenBlock> = None;

    for (i, raw) in src.lines().enumerate() {
        let line = i + 1;
        let s = strip_comment(raw).trim();
        if s.is_empty() {
            continue;
        }
        if !header {
            if s != "onuri.ir 0" {
                return Err(err(line, "file must start with `onuri.ir 0`"));
            }
            header = true;
            continue;
        }

        if let Some(f) = func.as_mut() {
            if s == "}" {
                if block.is_some() {
                    return Err(err(line, "block has no terminator"));
                }
                if f.blocks.is_empty() {
                    return Err(err(line, "function has no blocks"));
                }
                m.fns.push(func.take().unwrap());
                continue;
            }
            if let Some(head) = s.strip_prefix('^') {
                if block.is_some() {
                    return Err(err(line, "previous block has no terminator"));
                }
                let head = head
                    .strip_suffix(':')
                    .ok_or_else(|| err(line, "block label must end with `:`"))?;
                let (label, ps) = match head.find('(') {
                    Some(o) => {
                        let inner = head[o + 1..]
                            .strip_suffix(')')
                            .ok_or_else(|| err(line, "missing `)`"))?;
                        (head[..o].to_string(), params(inner, line)?)
                    }
                    None => (head.to_string(), Vec::new()),
                };
                block = Some(OpenBlock {
                    label,
                    params: ps,
                    insts: Vec::new(),
                });
                continue;
            }
            let b = block
                .as_mut()
                .ok_or_else(|| err(line, "instruction outside a block"))?;
            let (dest, body) = match s.split_once('=') {
                Some((d, rest)) if d.trim().starts_with('%') => {
                    (Some(value(d, line)?), rest.trim())
                }
                _ => (None, s),
            };
            let (name, rest) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
            if let Some(t) = term(name, rest, line)? {
                if dest.is_some() {
                    return Err(err(line, "a terminator has no result"));
                }
                let ob = block.take().unwrap();
                f.blocks.push(Block {
                    label: ob.label,
                    params: ob.params,
                    insts: ob.insts,
                    term: t,
                    term_line: line,
                });
            } else {
                b.insts.push(Inst {
                    dest,
                    op: op(name, rest, line)?,
                    line,
                });
            }
            continue;
        }

        if attr(s, &mut attrs, line)? {
            continue;
        }
        if let Some(rest) = s.strip_prefix("extern fn ") {
            let (sig, ret) = split_arrow(rest).ok_or_else(|| err(line, "extern needs `-> T`"))?;
            let (name, ps) = callee_types(sig, line)?;
            m.externs.push(Extern {
                name,
                params: ps,
                ret: ty(ret, line)?,
                attrs: std::mem::take(&mut attrs),
            });
        } else if let Some(rest) = s.strip_prefix("global ") {
            let (lhs, init) = rest
                .split_once('=')
                .ok_or_else(|| err(line, "global needs `= literal`"))?;
            let (name, t) = lhs
                .split_once(':')
                .ok_or_else(|| err(line, "global needs `@g: T`"))?;
            m.globals.push(Global {
                name: global_name(name, line)?,
                ty: ty(t, line)?,
                init: lit(init, line)?,
                bytes: None,
                elems: None,
            });
        } else if let Some(rest) = s.strip_prefix("rodata ") {
            let (lhs, init) = rest
                .split_once('=')
                .ok_or_else(|| err(line, "rodata needs `= b\"…\"`"))?;
            let (name, t) = lhs
                .split_once(':')
                .ok_or_else(|| err(line, "rodata needs `@g: [u8; N]`"))?;
            // `= b"…"` (bytes) or `= [lit, …]` (a typed array: its scalar leaves in order).
            let (bytes, elems) = match init.trim().strip_prefix('[') {
                Some(list) => {
                    let list = list
                        .strip_suffix(']')
                        .ok_or_else(|| err(line, "rodata needs `= [lit, …]`"))?;
                    let es = list
                        .split(',')
                        .map(|l| lit(l, line))
                        .collect::<R<Vec<_>>>()?;
                    (None, Some(es))
                }
                None => (Some(byte_string(init, line)?), None),
            };
            m.globals.push(Global {
                name: global_name(name, line)?,
                ty: ty(t, line)?,
                init: Lit::Int(0),
                bytes,
                elems,
            });
        } else if let Some(rest) = s.strip_prefix("fn ") {
            let rest = rest
                .strip_suffix('{')
                .ok_or_else(|| err(line, "function header must end with `{`"))?;
            let (sig, ret) = split_arrow(rest).ok_or_else(|| err(line, "function needs `-> T`"))?;
            let open = sig
                .find('(')
                .ok_or_else(|| err(line, "function needs `(params)`"))?;
            let inner = sig[open + 1..]
                .trim()
                .strip_suffix(')')
                .ok_or_else(|| err(line, "missing `)`"))?;
            func = Some(Func {
                name: global_name(&sig[..open], line)?,
                params: params(inner, line)?,
                ret: ty(ret, line)?,
                attrs: std::mem::take(&mut attrs),
                blocks: Vec::new(),
                line,
            });
        } else {
            return Err(err(line, format!("unexpected line `{s}`")));
        }
    }
    if func.is_some() {
        return Err(err(src.lines().count(), "unclosed function"));
    }
    if !header {
        return Err(err(1, "file must start with `onuri.ir 0`"));
    }
    Ok(m)
}

/// Comments start with `;` outside `[...]` (array types use `;`).
fn strip_comment(raw: &str) -> &str {
    let mut depth = 0i32;
    for (i, c) in raw.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ';' if depth == 0 => return &raw[..i],
            _ => {}
        }
    }
    raw
}

/// `@name(T, T)` -> ("@name", [T, T])
fn callee_types(s: &str, line: usize) -> R<(String, Vec<Ty>)> {
    let s = s.trim();
    let open = s
        .find('(')
        .ok_or_else(|| err(line, "extern needs `(types)`"))?;
    let inner = s[open + 1..]
        .strip_suffix(')')
        .ok_or_else(|| err(line, "missing `)`"))?;
    let ts = split_top(inner, ',')
        .iter()
        .map(|t| ty(t, line))
        .collect::<R<_>>()?;
    Ok((global_name(&s[..open], line)?, ts))
}
