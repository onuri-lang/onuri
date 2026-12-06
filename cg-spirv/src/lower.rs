//! Lowering of `handler(kernel)` functions to a SPIR-V compute module.
//!
//! What lowers (everything else is `unsupported_spirv`, naming the instruction and the
//! function; there is no host fallback, G1 and the VALUES red flag):
//!
//! - **Types:** `i32`, `u32`, `bool` and `f32` values; `ptr<T, global>` kernel parameters;
//!   `gpu.shared_alloc` and `stack.alloc` of a scalar or of `[scalar; N]`.
//! - **Integers:** `add sub mul` `.wrap` (`.trap` needs a device trap, RFC-A item 3); `div rem`
//!   by a constant that cannot trap (not 0; `-1` only with `.wrap` for `div`); `shl shr` by a
//!   constant less than 32; `and or xor not`; comparisons by signedness; `zext`/`sext` from
//!   `bool` and the same-width `zext`.
//! - **Floats** (ADR-0025 decision 5): `fadd fsub fmul fneg`, comparisons, `fcvt` from a
//!   32-bit integer, each `NoContraction`, with `SignedZeroInfNanPreserve 32` and
//!   `RoundingModeRTE 32` declared. `fdiv` is not correctly rounded on Vulkan and float-to-int
//!   `fcvt` traps, so both are rejected.
//! - **Memory:** `elem.addr`, `load`, `store`; `atomic.rmw add` on 32-bit integers with scope
//!   `workgroup` or `device` (G7; `system` has no Vulkan scope).
//! - **GPU:** `gpu.local_id`, `gpu.workgroup_id`, `gpu.barrier` (where [`crate::uniform`]
//!   proves it uniform), `gpu.shared_alloc`.
//! - **Control flow:** `br`, `cond_br` and `ret` in a graph [`crate::cfg`] can structure.
//!
//! Operands must agree in type as the interpreter requires (both operands of a binary
//! operation or a comparison, a stored value and its pointee, a block argument and its
//! parameter, a `bool` condition): an ill-typed kernel is refused whatever the verifier says.
//!
//! **Driver workarounds** (ADR-0027 decision 6, ADR-0039): no `OpSRem`; a zero initializer on
//! every `stack.alloc` array; `gpu.local_id` is the constant 0 in a dimension of size 1.
//!
//! **Interim kernel ABI** (until RFC-B item 1; ADR-0027): the `k`-th `ptr<T, global>`
//! parameter is the storage buffer at descriptor set 0, binding `k`, a runtime array of `T`
//! with stride 4; the scalar parameters, in order, are 4-byte members of one push-constant
//! block at offsets 0, 4, 8, .... The workgroup size is a lowering option ([`Options`]), as
//! SPIR-V fixes it in the module (RFC-A item 6).

use std::collections::HashMap;

use onuri_interp::Diag;
use onuri_interp::check;
use onuri_interp::ir::{self, BinOp, CmpOp, FOp, Func, Lit, Module, Op, Overflow, Space, Term, Ty};

use crate::cfg::{self, SMerge, STerm, Structured};
use crate::spirv::{self, en, op};
use crate::uniform;

/// Lowering options.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// `LocalSize x y 1` of every kernel: the workgroup size the host launches with.
    pub local_size: [u32; 2],
    /// Declare `DenormPreserve 32` in float kernels; only for a device that reports
    /// `shaderDenormPreserveFloat32` (ADR-0025 decision 5: declared then, never required).
    pub denorm_preserve: bool,
    /// Read `gpu.local_id` from the built-in in a dimension of size 1 too, where the lowering
    /// otherwise gives the constant 0 (ADR-0039 decision 2). Only for the probe that reports
    /// whether a driver still has the defect: the NVIDIA driver 580.178.04 gives wrong results
    /// for some kernels lowered so.
    pub builtin_local_id_of_size_1: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            local_size: [1, 1],
            denorm_preserve: false,
            builtin_local_id_of_size_1: false,
        }
    }
}

pub const UNSUPPORTED: &str = "unsupported_spirv";

fn unsupported(f: &Func, line: usize, inst: &str, why: impl Into<String>) -> Diag {
    let why = why.into();
    Diag::new(
        UNSUPPORTED,
        line,
        format!("{}: `{inst}` cannot be lowered to SPIR-V: {why}", f.name),
    )
    .with("fn", f.name.clone())
    .with("inst", inst.to_string())
}

/// The IR mnemonic of an instruction (`add.trap`, `heap.alloc`, ...).
pub fn mnemonic(o: &Op) -> String {
    let s = ir::print::op(o);
    match o {
        Op::AtomicAdd { .. } => "atomic.rmw add".into(),
        _ => s.split_whitespace().next().unwrap_or("").to_string(),
    }
}

fn is_i32(t: &Ty) -> bool {
    matches!(t, Ty::Int { bits: 32, .. })
}
fn is_scalar(t: &Ty) -> bool {
    is_i32(t) || matches!(t, Ty::Bool | Ty::Float { bits: 32 })
}
fn signed(t: &Ty) -> bool {
    matches!(t, Ty::Int { signed: true, .. })
}
/// A scalar, or a one-dimensional array of scalars: the objects `gpu.shared_alloc` and
/// `stack.alloc` may make.
fn local_object(t: &Ty) -> bool {
    match t {
        Ty::Array(e, n) => is_scalar(e) && *n > 0 && *n <= u32::MAX as u64,
        t => is_scalar(t),
    }
}
/// The value of a 32-bit integer literal, as its type reads the bits.
fn norm(v: i128, t: &Ty) -> i128 {
    let bits = (v as u64 & 0xFFFF_FFFF) as u32;
    if signed(t) {
        bits as i32 as i128
    } else {
        bits as i128
    }
}

/// Lowers every `handler(kernel)` function of `m` (after verification, the capability check
/// and `ir::prune`) to one SPIR-V module with an entry point per kernel. The result is the
/// module's words; [`spirv::to_bytes`] gives the `.spv` file.
pub fn lower(m: &Module, opts: &Options) -> Result<Vec<u32>, Diag> {
    check::check(m).map_err(|mut e| e.remove(0))?;
    let m = ir::prune(m, &[])?;
    let kernels: Vec<&Func> = m.fns.iter().filter(|f| f.attrs.kernel).collect();
    if kernels.is_empty() {
        return Err(Diag::new(
            UNSUPPORTED,
            0,
            "the module has no `handler(kernel)` function",
        ));
    }
    let [x, y] = opts.local_size;
    if x == 0 || y == 0 {
        return Err(Diag::new(
            UNSUPPORTED,
            0,
            "the workgroup size must not be empty",
        ));
    }
    let mut cx = Cx::new(opts);
    for f in kernels {
        if !f.attrs.gpu {
            return Err(unsupported(
                f,
                f.line,
                "handler(kernel)",
                "a kernel must be `cap(gpu)`",
            ));
        }
        let types = scan(f)?;
        let s = cfg::structure(f).map_err(|(b, why)| {
            unsupported(
                f,
                f.blocks[b].term_line,
                "control flow",
                format!("^{}: {why} (RFC-A item 7)", f.blocks[b].label),
            )
        })?;
        uniform::check_barriers(f, &s)
            .map_err(|(line, why)| unsupported(f, line, "gpu.barrier", why))?;
        cx.kernel(f, &types, &s)?;
    }
    Ok(cx.m.finish())
}

/// The type of every value of the kernel `f` (parameters, block parameters and instruction
/// results), or the refusal [`lower`] would give for its instructions and types. For tools
/// that rewrite a kernel and must keep it well typed (the test reducer).
pub fn value_types(f: &Func) -> Result<HashMap<String, Ty>, Diag> {
    scan(f)
}

/// The type of every value of `f`, after checking that each instruction, terminator and
/// type is in the subset that lowers.
fn scan(f: &Func) -> Result<HashMap<String, Ty>, Diag> {
    let mut ty: HashMap<String, Ty> = HashMap::new();
    if f.ret != Ty::Unit {
        return Err(unsupported(f, f.line, "ret", "a kernel returns nothing"));
    }
    for (p, t) in &f.params {
        let ok = match t {
            Ty::Ptr {
                volatile: false,
                pointee,
                space: Space::Global,
            } => is_i32(pointee) || **pointee == Ty::Float { bits: 32 },
            Ty::Ptr { space, .. } if *space != Space::Global => {
                return Err(unsupported(
                    f,
                    f.line,
                    "kernel parameter",
                    format!(
                        "`{p}` is a `{}` pointer; a kernel buffer is `ptr<T, global>` (G2: a frontend kernel gets `private` until RFC-A item 1)",
                        ir::print::ty(t)
                    ),
                ));
            }
            t => is_i32(t) || *t == Ty::Float { bits: 32 },
        };
        if !ok {
            return Err(unsupported(
                f,
                f.line,
                "kernel parameter",
                format!(
                    "`{p}: {}`: a kernel takes `ptr<T, global>` buffers and `i32`/`u32`/`f32` scalars, T one of those",
                    ir::print::ty(t)
                ),
            ));
        }
        ty.insert(p.clone(), t.clone());
    }
    let scalars = f
        .params
        .iter()
        .filter(|(_, t)| !matches!(t, Ty::Ptr { .. }))
        .count();
    if scalars > 32 {
        return Err(unsupported(
            f,
            f.line,
            "kernel parameter",
            format!(
                "{scalars} scalar parameters; the push-constant block holds 32 (128 bytes, Vulkan's guaranteed `maxPushConstantsSize`; ADR-0027 decision 2)"
            ),
        ));
    }
    for b in f.blocks.iter().skip(1) {
        for (p, t) in &b.params {
            if !is_scalar(t) {
                return Err(unsupported(
                    f,
                    b.term_line,
                    "block parameter",
                    format!(
                        "`{p}: {}`: only scalar block parameters lower (SPIR-V's logical addressing has no pointer variables)",
                        ir::print::ty(t)
                    ),
                ));
            }
            ty.insert(p.clone(), t.clone());
        }
    }
    // Result types, in passes until every value has one (blocks need not be in dominance
    // order in the text).
    let insts: Vec<&ir::Inst> = f.blocks.iter().flat_map(|b| &b.insts).collect();
    for i in &insts {
        check_op(f, i)?;
    }
    loop {
        let mut progress = false;
        let mut missing = None;
        for i in &insts {
            let Some(d) = &i.dest else { continue };
            if ty.contains_key(d) {
                continue;
            }
            match result_ty(&i.op, &ty) {
                Some(t) => {
                    ty.insert(d.clone(), t);
                    progress = true;
                }
                None => missing = Some(*i),
            }
        }
        match missing {
            None => break,
            Some(i) if !progress => {
                return Err(unsupported(
                    f,
                    i.line,
                    &mnemonic(&i.op),
                    "operand types unknown",
                ));
            }
            _ => {}
        }
    }
    // Operand types, now that all are known.
    for i in &insts {
        check_types(f, i, &ty)?;
    }
    for b in &f.blocks {
        check_edges(f, b, &ty)?;
        match &b.term {
            Term::Switch(..) => {
                return Err(unsupported(
                    f,
                    b.term_line,
                    "switch",
                    "not lowered yet; a `cond_br` chain does",
                ));
            }
            Term::Trap(_) => {
                return Err(unsupported(
                    f,
                    b.term_line,
                    "trap",
                    "a device trap is RFC-A item 3",
                ));
            }
            Term::Ret(Some(_)) => {
                return Err(unsupported(
                    f,
                    b.term_line,
                    "ret",
                    "a kernel returns nothing",
                ));
            }
            _ => {}
        }
    }
    Ok(ty)
}

/// Checks the types on the block's outgoing edges: a `cond_br` condition is `bool`, and every
/// block argument has the type of the parameter it is stored into. The lowering keeps a block
/// parameter in a `Function` variable of the parameter's type and stores each argument into it
/// ([`Cx::edge_stores`]), so an argument of another type would be an `OpStore` of the wrong
/// type: an invalid module, on which the drivers and the interpreter gave three different
/// answers (review of #184). cg-spirv refuses it whatever the verifier accepts.
fn check_edges(f: &Func, b: &ir::Block, ty: &HashMap<String, Ty>) -> Result<(), Diag> {
    match &b.term {
        Term::Br(t, args) => check_edge(f, b, "br", t, args, ty),
        Term::CondBr(c, t, e) => {
            if ty.get(c) != Some(&Ty::Bool) {
                return Err(unsupported(
                    f,
                    b.term_line,
                    "cond_br",
                    format!(
                        "ill-typed: the condition `{c}` is `{}`, not `bool`",
                        ty.get(c).map_or("undefined".into(), ir::print::ty)
                    ),
                ));
            }
            check_edge(f, b, "cond_br", &t.0, &t.1, ty)?;
            check_edge(f, b, "cond_br", &e.0, &e.1, ty)
        }
        _ => Ok(()),
    }
}

fn check_edge(
    f: &Func,
    b: &ir::Block,
    name: &str,
    target: &str,
    args: &[String],
    ty: &HashMap<String, Ty>,
) -> Result<(), Diag> {
    let no = |why: String| Err(unsupported(f, b.term_line, name, why));
    let Some(tb) = f.blocks.iter().find(|x| x.label == target) else {
        return no(format!("ill-formed: no block `^{target}`"));
    };
    if tb.params.len() != args.len() {
        return no(format!(
            "ill-typed: {} arguments for the {} parameters of `^{target}`",
            args.len(),
            tb.params.len()
        ));
    }
    for ((p, pt), a) in tb.params.iter().zip(args) {
        if ty.get(a) != Some(pt) {
            return no(format!(
                "ill-typed: the argument `{a}: {}` for the parameter `{p}: {}` of `^{target}`",
                ty.get(a).map_or("undefined".into(), ir::print::ty),
                ir::print::ty(pt)
            ));
        }
    }
    Ok(())
}

/// Rejects instructions outside the subset, before types are known.
fn check_op(f: &Func, i: &ir::Inst) -> Result<(), Diag> {
    let name = mnemonic(&i.op);
    let no = |why: &str| Err(unsupported(f, i.line, &name, why));
    match &i.op {
        Op::Const(t, l) if is_scalar(t) => match (t, l) {
            (Ty::Bool, Lit::Bool(_)) | (Ty::Float { .. }, Lit::Float(..) | Lit::Int(_)) => Ok(()),
            (Ty::Int { signed, .. }, Lit::Int(v)) => {
                let (lo, hi) = if *signed {
                    (i32::MIN as i128, i32::MAX as i128)
                } else {
                    (0, u32::MAX as i128)
                };
                if (lo..=hi).contains(v) {
                    Ok(())
                } else {
                    no(&format!(
                        "the literal {v} does not fit `{}` (the interpreter refuses it too)",
                        ir::print::ty(t)
                    ))
                }
            }
            _ => no(&format!(
                "a literal that is not a `{}` (the interpreter refuses it too)",
                ir::print::ty(t)
            )),
        },
        Op::Const(t, _) => no(&format!(
            "type `{}` (32-bit scalars only)",
            ir::print::ty(t)
        )),
        Op::Bin(BinOp::Add | BinOp::Sub | BinOp::Mul, Some(Overflow::Trap), ..) => {
            no("overflow trap needs a device trap (RFC-A item 3); `.wrap` lowers")
        }
        Op::Bin(..) | Op::Not(_) | Op::Cmp(..) | Op::Zext(..) | Op::Sext(..) => Ok(()),
        Op::ElemAddr(..) | Op::Load(_) | Op::Store(..) => Ok(()),
        Op::AtomicAdd { scope, order, .. } => {
            if scope == "system" {
                return no(
                    "Vulkan has no `CrossDevice` scope; `system` waits for RFC-A item 8 (G7)",
                );
            }
            if !matches!(
                order.as_str(),
                "relaxed" | "acquire" | "release" | "acq_rel" | "seq_cst"
            ) {
                return no("unknown order");
            }
            Ok(())
        }
        Op::AtomicLoad(_) | Op::AtomicStore(..) => no(
            "IR v0 does not keep the order and scope of `atomic.load`/`atomic.store`, so G7's exact scope mapping is not possible",
        ),
        Op::GpuLocalId(_) | Op::GpuWorkgroupId(_) | Op::GpuBarrier => Ok(()),
        Op::GpuSharedAlloc(t) | Op::StackAlloc(t) if local_object(t) => Ok(()),
        Op::GpuSharedAlloc(t) | Op::StackAlloc(t) => no(&format!(
            "type `{}` (a 32-bit scalar or a one-dimensional array of them)",
            ir::print::ty(t)
        )),
        Op::FBin(FOp::Div, ..) => no(
            "`OpFDiv` is not correctly rounded on Vulkan (2.5 ULP), so it would break ADR-0025's exactness rule (decision 5)",
        ),
        Op::FBin(..) | Op::FNeg(_) => Ok(()),
        Op::FCvt(t, _) if *t == (Ty::Float { bits: 32 }) => Ok(()),
        Op::FCvt(..) => {
            no("float-to-integer conversion traps on NaN or out of range (RFC-A item 3)")
        }
        Op::BoundsCheck(..) => {
            no("a bounds check traps on failure, and a device trap is RFC-A item 3")
        }
        // Issue #115: `rodata` (a const table, a text literal) and every other global are host
        // objects, and a host address is never valid on the device (G2, RFC-0012 4.1). The
        // device's constant data is RFC-A item 4; until then the address is refused, so no
        // lowered kernel reads through it.
        Op::GlobalAddr(_) => no(
            "a global or `rodata` object is host memory, and a host address is never valid on the device (G2, issue #115); device constant data is RFC-A item 4",
        ),
        Op::Call(..) => no("calls do not lower yet; only kernel bodies do"),
        Op::Trunc(..) => no("no narrower type lowers"),
        _ => no("not in cg-spirv's subset"),
    }
}

fn result_ty(o: &Op, ty: &HashMap<String, Ty>) -> Option<Ty> {
    let u32t = Ty::Int {
        signed: false,
        bits: 32,
    };
    Some(match o {
        Op::Const(t, _) | Op::Zext(t, _) | Op::Sext(t, _) | Op::FCvt(t, _) => t.clone(),
        Op::Bin(_, _, a, _) | Op::Not(a) | Op::FBin(_, a, _) | Op::FNeg(a) => ty.get(a)?.clone(),
        Op::Cmp(..) => Ty::Bool,
        Op::ElemAddr(p, _) => match ty.get(p)? {
            Ty::Ptr {
                pointee,
                space,
                volatile,
            } => match &**pointee {
                Ty::Array(e, _) => Ty::Ptr {
                    pointee: e.clone(),
                    space: *space,
                    volatile: *volatile,
                },
                _ => ty.get(p)?.clone(),
            },
            _ => return None,
        },
        Op::Load(p) | Op::AtomicAdd { ptr: p, .. } => match ty.get(p)? {
            Ty::Ptr { pointee, .. } => (**pointee).clone(),
            _ => return None,
        },
        Op::GpuLocalId(_) | Op::GpuWorkgroupId(_) => u32t,
        Op::GpuSharedAlloc(t) => Ty::Ptr {
            volatile: false,
            pointee: Box::new(t.clone()),
            space: Space::Shared,
        },
        Op::StackAlloc(t) => Ty::Ptr {
            volatile: false,
            pointee: Box::new(t.clone()),
            space: Space::Private,
        },
        _ => return None,
    })
}

fn mixed(a: &Ty, b: &Ty) -> String {
    format!(
        "ill-typed: operands of `{}` and `{}`",
        ir::print::ty(a),
        ir::print::ty(b)
    )
}

/// Checks operand types and constant operands. Both operands of a binary operation or a
/// comparison have one type, and a stored value has the pointee's type, as the interpreter
/// requires at run time: a module with mixed types is not valid SPIR-V.
fn check_types(f: &Func, i: &ir::Inst, ty: &HashMap<String, Ty>) -> Result<(), Diag> {
    let name = mnemonic(&i.op);
    let no = |why: String| Err(unsupported(f, i.line, &name, why));
    let t = |v: &String| ty[v].clone();
    let consts: HashMap<&str, &Lit> = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| match (&i.dest, &i.op) {
            (Some(d), Op::Const(_, l)) => Some((d.as_str(), l)),
            _ => None,
        })
        .collect();
    match &i.op {
        Op::Bin(op, ovf, a, b) => {
            let ta = t(a);
            let logic = matches!(op, BinOp::And | BinOp::Or | BinOp::Xor);
            if !(is_i32(&ta) || (logic && ta == Ty::Bool)) {
                return no(format!("operand type `{}`", ir::print::ty(&ta)));
            }
            if t(b) != ta {
                return no(mixed(&ta, &t(b)));
            }
            match op {
                BinOp::Div | BinOp::Rem => match consts.get(b.as_str()) {
                    Some(Lit::Int(c)) => {
                        let c = norm(*c, &ta);
                        if c == 0 {
                            return no(
                                "division by the constant 0 always traps (RFC-A item 3)".into()
                            );
                        }
                        if c == -1 && *op == BinOp::Div && *ovf == Some(Overflow::Trap) {
                            return no("`div.trap` by -1 traps on the minimum value (RFC-A item 3); `div.wrap` lowers".into());
                        }
                    }
                    _ => {
                        return no("division by a value that is not a constant traps on zero, and a device trap is RFC-A item 3".into());
                    }
                },
                BinOp::Shl | BinOp::Shr => match consts.get(b.as_str()) {
                    Some(Lit::Int(c)) if (0..32).contains(&norm(*c, &ta)) => {}
                    _ => {
                        return no("a shift by an amount that is not a constant below 32 may trap (RFC-A item 3)".into());
                    }
                },
                _ => {}
            }
            Ok(())
        }
        Op::Not(a) => {
            let ta = t(a);
            if is_i32(&ta) || ta == Ty::Bool {
                Ok(())
            } else {
                no(format!("operand type `{}`", ir::print::ty(&ta)))
            }
        }
        Op::Cmp(_, a, b) | Op::FBin(_, a, b) if t(a) != t(b) => no(mixed(&t(a), &t(b))),
        Op::Cmp(c, a, _) => match t(a) {
            ta if is_i32(&ta) || ta == (Ty::Float { bits: 32 }) => Ok(()),
            Ty::Bool if matches!(c, CmpOp::Eq | CmpOp::Ne) => Ok(()),
            ta => no(format!("comparison of `{}`", ir::print::ty(&ta))),
        },
        Op::Zext(to, a) | Op::Sext(to, a) => {
            let ta = t(a);
            if is_i32(to) && (ta == Ty::Bool || is_i32(&ta)) {
                Ok(())
            } else {
                no(format!(
                    "`{}` to `{}` (only `bool` or 32-bit to 32-bit)",
                    ir::print::ty(&ta),
                    ir::print::ty(to)
                ))
            }
        }
        Op::FBin(_, a, _) | Op::FNeg(a) if t(a) != (Ty::Float { bits: 32 }) => {
            no(format!("type `{}` (f32 only)", ir::print::ty(&t(a))))
        }
        Op::FCvt(_, a) if !is_i32(&t(a)) => no(format!(
            "conversion from `{}` (a 32-bit integer to f32 only)",
            ir::print::ty(&t(a))
        )),
        Op::ElemAddr(p, x) => {
            if !is_i32(&t(x)) {
                return no(format!(
                    "index type `{}` (32-bit only)",
                    ir::print::ty(&t(x))
                ));
            }
            match &ty[p] {
                Ty::Ptr { pointee, .. } if is_scalar(pointee) || local_object(pointee) => Ok(()),
                pt => no(format!("pointer type `{}`", ir::print::ty(pt))),
            }
        }
        Op::Store(p, v) | Op::AtomicAdd { ptr: p, val: v, .. } if matches!(&ty[p], Ty::Ptr { pointee, .. } if **pointee != ty[v]) => {
            no(format!(
                "ill-typed: a `{}` value through `{}`",
                ir::print::ty(&ty[v]),
                ir::print::ty(&ty[p])
            ))
        }
        Op::Load(p) | Op::Store(p, _) => match &ty[p] {
            Ty::Ptr { pointee, .. } if is_scalar(pointee) => Ok(()),
            pt => no(format!(
                "access through `{}` (scalars only)",
                ir::print::ty(pt)
            )),
        },
        Op::AtomicAdd { ptr, .. } => match &ty[ptr] {
            Ty::Ptr {
                pointee,
                space: Space::Global | Space::Shared,
                ..
            } if is_i32(pointee) => Ok(()),
            Ty::Ptr {
                pointee,
                space: Space::Global | Space::Shared,
                ..
            } if **pointee == (Ty::Float { bits: 32 }) => no(
                "a float atomic add needs `VK_EXT_shader_atomic_float` (L2a, not lowered yet)"
                    .into(),
            ),
            pt => no(format!(
                "atomic on `{}` (a 32-bit integer in a buffer or shared memory only)",
                ir::print::ty(pt)
            )),
        },
        _ => Ok(()),
    }
}

/// A pointer known at compile time: SPIR-V's logical addressing has no pointer arithmetic, so
/// every pointer value is a variable plus an element index, turned into an `OpAccessChain` at
/// the access.
#[derive(Clone)]
struct PtrV {
    var: u32,
    class: u32,
    /// A storage buffer: the variable is a block whose member 0 is the runtime array.
    buffer: bool,
    /// The length of a fixed array object; `None` for a scalar object or a buffer.
    len: Option<u64>,
    /// The element type.
    elem: Ty,
    /// The element index (id, and its value when constant); `None` for the whole object
    /// (index 0 of a buffer).
    index: Option<(u32, Option<i128>)>,
}

#[derive(Clone)]
enum V {
    Id(u32),
    Ptr(PtrV),
}

struct Cx<'o> {
    m: spirv::Module,
    opts: &'o Options,
    lid: Option<u32>,
    wid: Option<u32>,
}

impl<'o> Cx<'o> {
    fn new(opts: &'o Options) -> Self {
        let mut m = spirv::Module::new();
        m.capability(en::CAP_SHADER);
        Cx {
            m,
            opts,
            lid: None,
            wid: None,
        }
    }

    fn ty(&mut self, t: &Ty) -> u32 {
        match t {
            Ty::Bool => self.m.ty_bool(),
            Ty::Float { .. } => self.m.ty_f32(),
            Ty::Array(e, n) => {
                let e = self.ty(e);
                self.m.ty_array(e, *n as u32)
            }
            Ty::Unit => self.m.ty_void(),
            Ty::Int { signed: true, .. } => self.m.ty_i32(),
            _ => self.m.ty_u32(),
        }
    }

    fn c_u32(&mut self, v: u32) -> u32 {
        let u = self.m.ty_u32();
        self.m.const_u32(u, v)
    }

    /// Whether `gpu.local_id d` is the constant 0: the workgroup has size 1 in dimension `d`
    /// (always so in z, `LocalSize x y 1`).
    fn local_id_is_zero(&self, d: u8) -> bool {
        !self.opts.builtin_local_id_of_size_1
            && self.opts.local_size.get(d as usize).is_none_or(|&n| n == 1)
    }

    /// The `Input` variable of a built-in `uvec3`, made once per module.
    fn builtin(&mut self, which: u32) -> u32 {
        let slot = if which == en::BUILTIN_LOCAL_INVOCATION_ID {
            self.lid
        } else {
            self.wid
        };
        if let Some(v) = slot {
            return v;
        }
        let u = self.m.ty_u32();
        let v3 = self.m.ty_vec(u, 3);
        let p = self.m.ty_ptr(en::SC_INPUT, v3);
        let var = self.m.global_var(p, en::SC_INPUT);
        self.m.decorate(var, en::DEC_BUILTIN, &[which]);
        if which == en::BUILTIN_LOCAL_INVOCATION_ID {
            self.m.name(var, "gl_LocalInvocationID");
            self.lid = Some(var);
        } else {
            self.m.name(var, "gl_WorkGroupID");
            self.wid = Some(var);
        }
        var
    }

    fn kernel(
        &mut self,
        f: &Func,
        types: &HashMap<String, Ty>,
        s: &Structured,
    ) -> Result<(), Diag> {
        let mut interface: Vec<u32> = Vec::new();
        let mut vals: HashMap<String, V> = HashMap::new();
        let uses_float = types.values().any(|t| {
            matches!(t, Ty::Float { .. })
                || matches!(t, Ty::Ptr { pointee, .. } if matches!(**pointee, Ty::Float { .. }))
        });

        // Buffers and push constants (the interim ABI of ADR-0027).
        let mut scalars: Vec<(&String, &Ty)> = Vec::new();
        let mut binding = 0;
        for (p, t) in &f.params {
            match t {
                Ty::Ptr { pointee, .. } => {
                    let e = self.ty(pointee);
                    let arr = self.m.ty_runtime_array(e);
                    self.m.decorate(arr, en::DEC_ARRAY_STRIDE, &[4]);
                    let st = self.m.ty_struct(&[arr]);
                    self.m.decorate(st, en::DEC_BLOCK, &[]);
                    self.m.member_decorate(st, 0, en::DEC_OFFSET, &[0]);
                    let pt = self.m.ty_ptr(en::SC_STORAGE_BUFFER, st);
                    let var = self.m.global_var(pt, en::SC_STORAGE_BUFFER);
                    self.m.decorate(var, en::DEC_DESCRIPTOR_SET, &[0]);
                    self.m.decorate(var, en::DEC_BINDING, &[binding]);
                    self.m.name(var, p.trim_start_matches('%'));
                    binding += 1;
                    interface.push(var);
                    vals.insert(
                        p.clone(),
                        V::Ptr(PtrV {
                            var,
                            class: en::SC_STORAGE_BUFFER,
                            buffer: true,
                            len: None,
                            elem: (**pointee).clone(),
                            index: None,
                        }),
                    );
                }
                t => scalars.push((p, t)),
            }
        }
        let pc = if scalars.is_empty() {
            None
        } else {
            let members: Vec<u32> = scalars.iter().map(|(_, t)| self.ty(t)).collect();
            let st = self.m.ty_struct(&members);
            self.m.decorate(st, en::DEC_BLOCK, &[]);
            for k in 0..members.len() {
                self.m
                    .member_decorate(st, k as u32, en::DEC_OFFSET, &[4 * k as u32]);
            }
            let pt = self.m.ty_ptr(en::SC_PUSH_CONSTANT, st);
            let var = self.m.global_var(pt, en::SC_PUSH_CONSTANT);
            self.m.name(var, "params");
            interface.push(var);
            Some(var)
        };

        // Shared memory: one Workgroup variable per `gpu.shared_alloc`.
        for b in &f.blocks {
            for i in &b.insts {
                if let (Some(d), Op::GpuSharedAlloc(t)) = (&i.dest, &i.op) {
                    let ot = self.ty(t);
                    let pt = self.m.ty_ptr(en::SC_WORKGROUP, ot);
                    let var = self.m.global_var(pt, en::SC_WORKGROUP);
                    self.m.name(var, d.trim_start_matches('%'));
                    interface.push(var);
                    vals.insert(d.clone(), V::Ptr(local_ptr(var, en::SC_WORKGROUP, t)));
                }
                match &i.op {
                    Op::GpuLocalId(d) if !self.local_id_is_zero(*d) => {
                        interface.push(self.builtin(en::BUILTIN_LOCAL_INVOCATION_ID))
                    }
                    Op::GpuWorkgroupId(_) => interface.push(self.builtin(en::BUILTIN_WORKGROUP_ID)),
                    _ => {}
                }
            }
        }
        interface.sort();
        interface.dedup();

        let void = self.m.ty_void();
        let fnty = self.m.ty_fn(void, &[]);
        let fid = self.m.id();
        self.m.name(fid, f.name.trim_start_matches('@'));
        let labels: Vec<u32> = (0..s.blocks.len()).map(|_| self.m.id()).collect();
        let mut fc = FnCx {
            f,
            types,
            vals,
            consts: HashMap::new(),
            param_vars: HashMap::new(),
            idx: f
                .blocks
                .iter()
                .enumerate()
                .map(|(i, b)| (b.label.clone(), i))
                .collect(),
            code: Vec::new(),
        };
        spirv::inst(&mut fc.code, op::FUNCTION, &[void, fid, 0, fnty]);

        for (k, &sid) in s.order.iter().enumerate() {
            let sb = &s.blocks[sid];
            spirv::inst(&mut fc.code, op::LABEL, &[labels[sid]]);
            if k == 0 {
                // Function variables: block parameters and stack slots, then the scalar
                // parameters from the push constants.
                for (bi, b) in f.blocks.iter().enumerate().skip(1) {
                    if s.content[bi].is_none() {
                        continue;
                    }
                    for (p, t) in &b.params {
                        let ot = self.ty(t);
                        let pt = self.m.ty_ptr(en::SC_FUNCTION, ot);
                        let var = self.m.id();
                        spirv::inst(&mut fc.code, op::VARIABLE, &[pt, var, en::SC_FUNCTION]);
                        fc.param_vars.insert(p.clone(), var);
                    }
                }
                for b in &f.blocks {
                    for i in &b.insts {
                        if let (Some(d), Op::StackAlloc(t)) = (&i.dest, &i.op) {
                            let ot = self.ty(t);
                            let pt = self.m.ty_ptr(en::SC_FUNCTION, ot);
                            let var = self.m.id();
                            let mut operands = vec![pt, var, en::SC_FUNCTION];
                            // An array gets a zero initializer: without one, the NVIDIA
                            // driver 580.178.04 reads 0 through a non-constant index from an
                            // element a push-constant value was stored into (ADR-0039
                            // decision 1). No kernel may rely on the zero: a read before a
                            // store is still an error on the interpreter.
                            if matches!(t, Ty::Array(..)) {
                                operands.push(self.m.const_null(ot));
                            }
                            spirv::inst(&mut fc.code, op::VARIABLE, &operands);
                            fc.vals
                                .insert(d.clone(), V::Ptr(local_ptr(var, en::SC_FUNCTION, t)));
                        }
                    }
                }
                for (k, (p, t)) in scalars.iter().enumerate() {
                    let st = self.ty(t);
                    let pt = self.m.ty_ptr(en::SC_PUSH_CONSTANT, st);
                    let ck = self.c_u32(k as u32);
                    let ptr = self.m.id();
                    spirv::inst(
                        &mut fc.code,
                        op::ACCESS_CHAIN,
                        &[pt, ptr, pc.expect("push constants"), ck],
                    );
                    let v = self.m.id();
                    spirv::inst(&mut fc.code, op::LOAD, &[st, v, ptr]);
                    fc.vals.insert((*p).clone(), V::Id(v));
                }
            }
            if let Some(bi) = sb.ir {
                let b = &f.blocks[bi];
                if bi != 0 {
                    for (p, t) in &b.params {
                        let st = self.ty(t);
                        let v = self.m.id();
                        let var = fc.param_vars[p];
                        spirv::inst(&mut fc.code, op::LOAD, &[st, v, var]);
                        fc.vals.insert(p.clone(), V::Id(v));
                    }
                }
                for i in &b.insts {
                    self.inst(&mut fc, i)?;
                }
                self.edge_stores(&mut fc, b)?;
            }
            match sb.merge {
                SMerge::None => {}
                SMerge::Sel(ms) => spirv::inst(&mut fc.code, op::SELECTION_MERGE, &[labels[ms], 0]),
                SMerge::Loop(ms, c) => {
                    // Loop control `None`. Neither other one is usable: with `DontUnroll`
                    // Mesa's llvmpipe 25.1.5 crashes, and with `Unroll` its compiler does
                    // not finish on some kernels (ADR-0039 decision 2).
                    spirv::inst(&mut fc.code, op::LOOP_MERGE, &[labels[ms], labels[c], 0])
                }
            }
            match &sb.term {
                STerm::Br(t) => spirv::inst(&mut fc.code, op::BRANCH, &[labels[*t]]),
                STerm::Cond(c, t, e) => {
                    let c = fc.id(c);
                    spirv::inst(
                        &mut fc.code,
                        op::BRANCH_CONDITIONAL,
                        &[c, labels[*t], labels[*e]],
                    )
                }
                STerm::Ret => spirv::inst(&mut fc.code, op::RETURN, &[]),
                STerm::Unreachable => spirv::inst(&mut fc.code, op::UNREACHABLE, &[]),
            }
        }
        spirv::inst(&mut fc.code, op::FUNCTION_END, &[]);
        let code = std::mem::take(&mut fc.code);
        self.m.functions.extend(code);

        let name = f.name.trim_start_matches('@');
        self.m.entry_point(fid, name, &interface);
        let [x, y] = self.opts.local_size;
        self.m.execution_mode(fid, en::MODE_LOCAL_SIZE, &[x, y, 1]);
        if uses_float {
            self.m.capability(en::CAP_SIGNED_ZERO_INF_NAN_PRESERVE);
            self.m.capability(en::CAP_ROUNDING_MODE_RTE);
            self.m
                .execution_mode(fid, en::MODE_SIGNED_ZERO_INF_NAN_PRESERVE, &[32]);
            self.m
                .execution_mode(fid, en::MODE_ROUNDING_MODE_RTE, &[32]);
            if self.opts.denorm_preserve {
                self.m.capability(en::CAP_DENORM_PRESERVE);
                self.m.execution_mode(fid, en::MODE_DENORM_PRESERVE, &[32]);
            }
        }
        Ok(())
    }

    /// Stores the arguments of the block's outgoing edges into the target blocks' parameter
    /// variables. Only the target entered reads its variables, at its start, so storing the
    /// arguments of both edges of a `cond_br` is safe; two edges to one block choose each
    /// argument with `OpSelect`.
    fn edge_stores(&mut self, fc: &mut FnCx, b: &ir::Block) -> Result<(), Diag> {
        let target_params = |fc: &FnCx, t: &str| fc.f.blocks[fc.idx[t]].params.clone();
        match &b.term {
            Term::Br(t, args) => {
                for ((p, _), a) in target_params(fc, t).iter().zip(args) {
                    let (var, v) = (fc.param_vars[p], fc.id(a));
                    spirv::inst(&mut fc.code, op::STORE, &[var, v]);
                }
            }
            Term::CondBr(c, (t, ta), (e, ea)) if t == e => {
                let c = fc.id(c);
                for ((p, ty), (a, x)) in target_params(fc, t).iter().zip(ta.iter().zip(ea)) {
                    let st = self.ty(ty);
                    let r = self.m.id();
                    let (a, x) = (fc.id(a), fc.id(x));
                    spirv::inst(&mut fc.code, op::SELECT, &[st, r, c, a, x]);
                    spirv::inst(&mut fc.code, op::STORE, &[fc.param_vars[p], r]);
                }
            }
            Term::CondBr(_, (t, ta), (e, ea)) => {
                for (t, args) in [(t, ta), (e, ea)] {
                    for ((p, _), a) in target_params(fc, t).iter().zip(args) {
                        let (var, v) = (fc.param_vars[p], fc.id(a));
                        spirv::inst(&mut fc.code, op::STORE, &[var, v]);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// An `OpAccessChain` to the scalar `p` points at (or the variable itself).
    fn access(&mut self, fc: &mut FnCx, p: &PtrV, line: usize, inst: &str) -> Result<u32, Diag> {
        let et = self.ty(&p.elem);
        let pt = self.m.ty_ptr(p.class, et);
        let r = self.m.id();
        if p.buffer {
            let zero = self.c_u32(0);
            let ix = p.index.map_or(zero, |(i, _)| i);
            spirv::inst(&mut fc.code, op::ACCESS_CHAIN, &[pt, r, p.var, zero, ix]);
            return Ok(r);
        }
        match (p.len, p.index) {
            (Some(_), Some((ix, _))) => {
                spirv::inst(&mut fc.code, op::ACCESS_CHAIN, &[pt, r, p.var, ix]);
                Ok(r)
            }
            (None, _) => Ok(p.var),
            (Some(_), None) => Err(unsupported(
                fc.f,
                line,
                inst,
                "an access to a whole array (scalars only)",
            )),
        }
    }

    fn atomic_args(&mut self, order: &str, scope: &str, class: u32) -> (u32, u32) {
        let sc = if scope == "workgroup" {
            en::SCOPE_WORKGROUP
        } else {
            en::SCOPE_DEVICE
        };
        let ord = match order {
            "acquire" => en::SEM_ACQUIRE,
            "release" => en::SEM_RELEASE,
            "acq_rel" => en::SEM_ACQUIRE_RELEASE,
            "seq_cst" => en::SEM_SEQ_CST,
            _ => 0,
        };
        let mem = if ord == 0 {
            0
        } else if class == en::SC_WORKGROUP {
            en::SEM_WORKGROUP_MEMORY
        } else {
            en::SEM_UNIFORM_MEMORY
        };
        (self.c_u32(sc), self.c_u32(ord | mem))
    }

    fn inst(&mut self, fc: &mut FnCx, i: &ir::Inst) -> Result<(), Diag> {
        let name = mnemonic(&i.op);
        let dest_ty = i.dest.as_ref().map(|d| fc.types[d].clone());
        let rt = dest_ty.as_ref().map(|t| self.ty(t));
        let emit = |cx: &mut Self, fc: &mut FnCx, o: u16, operands: &[u32]| -> u32 {
            let r = cx.m.id();
            let mut ops = vec![rt.expect("result type"), r];
            ops.extend_from_slice(operands);
            spirv::inst(&mut fc.code, o, &ops);
            r
        };
        let result: Option<V> = match &i.op {
            Op::Const(t, l) => {
                let id = match (t, l) {
                    (Ty::Bool, Lit::Bool(b)) => self.m.const_bool(*b),
                    (Ty::Float { .. }, Lit::Float(_, x)) => {
                        let ft = self.m.ty_f32();
                        self.m.const_u32(ft, x.to_bits())
                    }
                    // An integer literal of a float type: one rounding to nearest-even, as the
                    // interpreter's `int_to_float` does (review of #158, B1).
                    (Ty::Float { .. }, Lit::Int(v)) => {
                        let x = if *v < 0 {
                            *v as i64 as f32
                        } else {
                            *v as u64 as f32
                        };
                        let ft = self.m.ty_f32();
                        self.m.const_u32(ft, x.to_bits())
                    }
                    (Ty::Int { .. }, Lit::Int(v)) => {
                        fc.consts.insert(i.dest.clone().expect("dest"), norm(*v, t));
                        let it = self.ty(t);
                        self.m.const_u32(it, *v as u32)
                    }
                    _ => {
                        return Err(unsupported(
                            fc.f,
                            i.line,
                            &name,
                            "a literal of another type",
                        ));
                    }
                };
                Some(V::Id(id))
            }
            Op::Bin(bop, _, a, b) => {
                let ta = fc.types[a].clone();
                let (x, y) = (fc.id(a), fc.id(b));
                let s = signed(&ta);
                let boolean = ta == Ty::Bool;
                let c = fc.consts.get(b).copied();
                let o = match bop {
                    BinOp::Add => op::I_ADD,
                    BinOp::Sub => op::I_SUB,
                    BinOp::Mul => op::I_MUL,
                    BinOp::And if boolean => op::LOGICAL_AND,
                    BinOp::Or if boolean => op::LOGICAL_OR,
                    BinOp::Xor if boolean => op::LOGICAL_NOT_EQUAL,
                    BinOp::And => op::BITWISE_AND,
                    BinOp::Or => op::BITWISE_OR,
                    BinOp::Xor => op::BITWISE_XOR,
                    // x / -1 wraps to -x; x % -1 is 0 (never traps: MIN % -1 = 0 is in range).
                    BinOp::Div if s && c == Some(-1) => {
                        let r = emit(self, fc, op::S_NEGATE, &[x]);
                        fc.vals.insert(i.dest.clone().expect("dest"), V::Id(r));
                        return Ok(());
                    }
                    BinOp::Rem if s && c == Some(-1) => {
                        let it = self.m.ty_i32();
                        let z = self.m.const_u32(it, 0);
                        fc.vals.insert(i.dest.clone().expect("dest"), V::Id(z));
                        return Ok(());
                    }
                    BinOp::Div if s => op::S_DIV,
                    BinOp::Div => op::U_DIV,
                    // x - (x / y) * y rather than `OpSRem`: the NVIDIA driver 580.178.04
                    // returns the unsigned remainder for `OpSRem` whenever an operand is
                    // negative (ADR-0027 decision 6). Exact for every y but 0 and -1, which
                    // are handled above.
                    BinOp::Rem if s => {
                        let q = emit(self, fc, op::S_DIV, &[x, y]);
                        let qy = emit(self, fc, op::I_MUL, &[q, y]);
                        let r = emit(self, fc, op::I_SUB, &[x, qy]);
                        fc.vals.insert(i.dest.clone().expect("dest"), V::Id(r));
                        return Ok(());
                    }
                    BinOp::Rem => op::U_MOD,
                    BinOp::Shl => op::SHIFT_LEFT_LOGICAL,
                    BinOp::Shr if s => op::SHIFT_RIGHT_ARITHMETIC,
                    BinOp::Shr => op::SHIFT_RIGHT_LOGICAL,
                };
                Some(V::Id(emit(self, fc, o, &[x, y])))
            }
            Op::Not(a) => {
                let o = if fc.types[a] == Ty::Bool {
                    op::LOGICAL_NOT
                } else {
                    op::NOT
                };
                let x = fc.id(a);
                Some(V::Id(emit(self, fc, o, &[x])))
            }
            Op::Cmp(c, a, b) => {
                let ta = fc.types[a].clone();
                let (x, y) = (fc.id(a), fc.id(b));
                let o = match (&ta, c) {
                    (Ty::Bool, CmpOp::Eq) => op::LOGICAL_EQUAL,
                    (Ty::Bool, _) => op::LOGICAL_NOT_EQUAL,
                    (Ty::Float { .. }, CmpOp::Eq) => op::F_ORD_EQUAL,
                    // IEEE: every comparison with NaN is false except `ne`.
                    (Ty::Float { .. }, CmpOp::Ne) => op::F_UNORD_NOT_EQUAL,
                    (Ty::Float { .. }, CmpOp::Lt) => op::F_ORD_LESS_THAN,
                    (Ty::Float { .. }, CmpOp::Le) => op::F_ORD_LESS_THAN_EQUAL,
                    (Ty::Float { .. }, CmpOp::Gt) => op::F_ORD_GREATER_THAN,
                    (Ty::Float { .. }, CmpOp::Ge) => op::F_ORD_GREATER_THAN_EQUAL,
                    (_, CmpOp::Eq) => op::I_EQUAL,
                    (_, CmpOp::Ne) => op::I_NOT_EQUAL,
                    (t, CmpOp::Lt) if signed(t) => op::S_LESS_THAN,
                    (t, CmpOp::Le) if signed(t) => op::S_LESS_THAN_EQUAL,
                    (t, CmpOp::Gt) if signed(t) => op::S_GREATER_THAN,
                    (t, CmpOp::Ge) if signed(t) => op::S_GREATER_THAN_EQUAL,
                    (_, CmpOp::Lt) => op::U_LESS_THAN,
                    (_, CmpOp::Le) => op::U_LESS_THAN_EQUAL,
                    (_, CmpOp::Gt) => op::U_GREATER_THAN,
                    (_, CmpOp::Ge) => op::U_GREATER_THAN_EQUAL,
                };
                Some(V::Id(emit(self, fc, o, &[x, y])))
            }
            Op::Zext(_, a) | Op::Sext(_, a) => {
                let x = fc.id(a);
                let to = rt.expect("result type");
                if fc.types[a] == Ty::Bool {
                    let (one, zero) = (self.m.const_u32(to, 1), self.m.const_u32(to, 0));
                    Some(V::Id(emit(self, fc, op::SELECT, &[x, one, zero])))
                } else if fc.types[a] == *dest_ty.as_ref().expect("dest") {
                    Some(V::Id(x))
                } else {
                    // A same-width `zext` only changes signedness: the same bits.
                    Some(V::Id(emit(self, fc, op::BITCAST, &[x])))
                }
            }
            Op::ElemAddr(p, x) => {
                let mut ptr = fc.ptr(p);
                let mut xi = fc.id(x);
                if signed(&fc.types[x]) {
                    // Indices and their sums are `u32`; the bits are the same.
                    let u = self.m.ty_u32();
                    let r = self.m.id();
                    spirv::inst(&mut fc.code, op::BITCAST, &[u, r, xi]);
                    xi = r;
                }
                let xc = fc.consts.get(x).copied();
                let scalar_obj = !ptr.buffer && ptr.len.is_none();
                if scalar_obj {
                    if xc != Some(0) {
                        return Err(unsupported(
                            fc.f,
                            i.line,
                            &name,
                            "a step off a scalar object (always out of bounds unless 0)",
                        ));
                    }
                } else {
                    ptr.index = Some(match ptr.index {
                        None => (xi, xc),
                        Some((o, oc)) => {
                            let r = self.m.id();
                            let u = self.m.ty_u32();
                            spirv::inst(&mut fc.code, op::I_ADD, &[u, r, o, xi]);
                            (r, oc.zip(xc).map(|(a, b)| a + b))
                        }
                    });
                    if let (Some(n), Some((_, Some(c)))) = (ptr.len, ptr.index)
                        && (c < 0 || c >= n as i128)
                    {
                        return Err(Diag::new(
                            UNSUPPORTED,
                            i.line,
                            format!("{}: `elem.addr` with the constant index {c} is outside the {n}-element object", fc.f.name),
                        )
                        .with("fn", fc.f.name.clone())
                        .with("inst", name));
                    }
                }
                Some(V::Ptr(ptr))
            }
            Op::Load(p) => {
                let ptr = fc.ptr(p);
                let a = self.access(fc, &ptr, i.line, &name)?;
                Some(V::Id(emit(self, fc, op::LOAD, &[a])))
            }
            Op::Store(p, v) => {
                let ptr = fc.ptr(p);
                let a = self.access(fc, &ptr, i.line, &name)?;
                let v = fc.id(v);
                spirv::inst(&mut fc.code, op::STORE, &[a, v]);
                None
            }
            Op::AtomicAdd {
                ptr: p,
                val,
                order,
                scope,
            } => {
                let ptr = fc.ptr(p);
                let a = self.access(fc, &ptr, i.line, &name)?;
                let (sc, sem) = self.atomic_args(order, scope, ptr.class);
                let v = fc.id(val);
                let r = self.m.id();
                let u = self.ty(&ptr.elem);
                spirv::inst(&mut fc.code, op::ATOMIC_I_ADD, &[u, r, a, sc, sem, v]);
                Some(V::Id(r))
            }
            // In a dimension of size 1 the local id is 0, and it is lowered as that constant:
            // the NVIDIA driver 580.178.04 miscompiles a loop that runs once and compares
            // with a value made from the built-in there (ADR-0039 decision 2).
            Op::GpuLocalId(d) if self.local_id_is_zero(*d) => {
                let u = self.m.ty_u32();
                Some(V::Id(self.m.const_u32(u, 0)))
            }
            Op::GpuLocalId(d) | Op::GpuWorkgroupId(d) => {
                let var = self.builtin(if matches!(i.op, Op::GpuLocalId(_)) {
                    en::BUILTIN_LOCAL_INVOCATION_ID
                } else {
                    en::BUILTIN_WORKGROUP_ID
                });
                let u = self.m.ty_u32();
                let v3 = self.m.ty_vec(u, 3);
                let v = self.m.id();
                spirv::inst(&mut fc.code, op::LOAD, &[v3, v, var]);
                Some(V::Id(emit(
                    self,
                    fc,
                    op::COMPOSITE_EXTRACT,
                    &[v, *d as u32],
                )))
            }
            Op::GpuBarrier => {
                // Workgroup execution and memory scope; makes shared and buffer writes of the
                // workgroup visible, as the interpreter's lockstep phases do.
                let wg = self.c_u32(en::SCOPE_WORKGROUP);
                let sem = self.c_u32(
                    en::SEM_ACQUIRE_RELEASE | en::SEM_UNIFORM_MEMORY | en::SEM_WORKGROUP_MEMORY,
                );
                spirv::inst(&mut fc.code, op::CONTROL_BARRIER, &[wg, wg, sem]);
                None
            }
            // Made at module or function start.
            Op::GpuSharedAlloc(_) | Op::StackAlloc(_) => None,
            Op::FBin(fop, a, b) => {
                let (x, y) = (fc.id(a), fc.id(b));
                let o = match fop {
                    FOp::Add => op::F_ADD,
                    FOp::Sub => op::F_SUB,
                    FOp::Mul => op::F_MUL,
                    FOp::Div => unreachable!("rejected by scan"),
                };
                let r = emit(self, fc, o, &[x, y]);
                self.m.decorate(r, en::DEC_NO_CONTRACTION, &[]);
                Some(V::Id(r))
            }
            Op::FNeg(a) => {
                let x = fc.id(a);
                let r = emit(self, fc, op::F_NEGATE, &[x]);
                self.m.decorate(r, en::DEC_NO_CONTRACTION, &[]);
                Some(V::Id(r))
            }
            Op::FCvt(_, a) => {
                let o = if signed(&fc.types[a]) {
                    op::CONVERT_S_TO_F
                } else {
                    op::CONVERT_U_TO_F
                };
                let x = fc.id(a);
                Some(V::Id(emit(self, fc, o, &[x])))
            }
            _ => return Err(unsupported(fc.f, i.line, &name, "not in cg-spirv's subset")),
        };
        if let (Some(d), Some(v)) = (&i.dest, result) {
            fc.vals.insert(d.clone(), v);
        }
        Ok(())
    }
}

fn local_ptr(var: u32, class: u32, t: &Ty) -> PtrV {
    let (len, elem) = match t {
        Ty::Array(e, n) => (Some(*n), (**e).clone()),
        t => (None, t.clone()),
    };
    PtrV {
        var,
        class,
        buffer: false,
        len,
        elem,
        index: None,
    }
}

struct FnCx<'f> {
    f: &'f Func,
    types: &'f HashMap<String, Ty>,
    vals: HashMap<String, V>,
    /// Integer constants by value name, read with their type's signedness.
    consts: HashMap<String, i128>,
    param_vars: HashMap<String, u32>,
    idx: HashMap<String, usize>,
    code: Vec<u32>,
}

impl FnCx<'_> {
    fn id(&self, v: &str) -> u32 {
        match &self.vals[v] {
            V::Id(i) => *i,
            V::Ptr(_) => panic!("{v} is a pointer"),
        }
    }
    fn ptr(&self, v: &str) -> PtrV {
        match &self.vals[v] {
            V::Ptr(p) => p.clone(),
            V::Id(_) => panic!("{v} is not a pointer"),
        }
    }
}
