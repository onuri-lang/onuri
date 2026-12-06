//! SPIR-V binary module writer (SPIR-V 1.5, the version Vulkan 1.2 consumes).
//!
//! Written from the SPIR-V specification (Khronos, "SPIR-V Specification", sections 2.3
//! "Physical Layout of a SPIR-V Module and Instruction", 2.4 "Logical Layout of a Module"
//! and 3 "Binary Form"); no SPIR-V library is linked (CONSTITUTION 2.1, 2.3).
//!
//! A module is a header of five words followed by instructions. Every instruction is one word
//! `word_count << 16 | opcode`, then its operands. The logical layout fixes the order of the
//! sections, which [`Module::finish`] concatenates.

use std::collections::HashMap;

pub const MAGIC: u32 = 0x0723_0203;
/// SPIR-V 1.5: `0x00 01 05 00`.
pub const VERSION_1_5: u32 = 0x0001_0500;

/// Opcodes (SPIR-V specification section 3.52, "Instructions").
pub mod op {
    pub const NAME: u16 = 5;
    pub const MEMORY_MODEL: u16 = 14;
    pub const ENTRY_POINT: u16 = 15;
    pub const EXECUTION_MODE: u16 = 16;
    pub const CAPABILITY: u16 = 17;
    pub const TYPE_VOID: u16 = 19;
    pub const TYPE_BOOL: u16 = 20;
    pub const TYPE_INT: u16 = 21;
    pub const TYPE_FLOAT: u16 = 22;
    pub const TYPE_VECTOR: u16 = 23;
    pub const TYPE_ARRAY: u16 = 28;
    pub const TYPE_RUNTIME_ARRAY: u16 = 29;
    pub const TYPE_STRUCT: u16 = 30;
    pub const TYPE_POINTER: u16 = 32;
    pub const TYPE_FUNCTION: u16 = 33;
    pub const CONSTANT_TRUE: u16 = 41;
    pub const CONSTANT_FALSE: u16 = 42;
    pub const CONSTANT: u16 = 43;
    pub const CONSTANT_NULL: u16 = 46;
    pub const FUNCTION: u16 = 54;
    pub const FUNCTION_END: u16 = 56;
    pub const VARIABLE: u16 = 59;
    pub const LOAD: u16 = 61;
    pub const STORE: u16 = 62;
    pub const ACCESS_CHAIN: u16 = 65;
    pub const DECORATE: u16 = 71;
    pub const MEMBER_DECORATE: u16 = 72;
    pub const COMPOSITE_EXTRACT: u16 = 81;
    pub const BITCAST: u16 = 124;
    pub const CONVERT_S_TO_F: u16 = 111;
    pub const CONVERT_U_TO_F: u16 = 112;
    pub const S_NEGATE: u16 = 126;
    pub const F_NEGATE: u16 = 127;
    pub const I_ADD: u16 = 128;
    pub const F_ADD: u16 = 129;
    pub const I_SUB: u16 = 130;
    pub const F_SUB: u16 = 131;
    pub const I_MUL: u16 = 132;
    pub const F_MUL: u16 = 133;
    pub const U_DIV: u16 = 134;
    pub const S_DIV: u16 = 135;
    pub const U_MOD: u16 = 137;
    pub const S_REM: u16 = 138;
    pub const LOGICAL_EQUAL: u16 = 164;
    pub const LOGICAL_NOT_EQUAL: u16 = 165;
    pub const LOGICAL_OR: u16 = 166;
    pub const LOGICAL_AND: u16 = 167;
    pub const LOGICAL_NOT: u16 = 168;
    pub const SELECT: u16 = 169;
    pub const I_EQUAL: u16 = 170;
    pub const I_NOT_EQUAL: u16 = 171;
    pub const U_GREATER_THAN: u16 = 172;
    pub const S_GREATER_THAN: u16 = 173;
    pub const U_GREATER_THAN_EQUAL: u16 = 174;
    pub const S_GREATER_THAN_EQUAL: u16 = 175;
    pub const U_LESS_THAN: u16 = 176;
    pub const S_LESS_THAN: u16 = 177;
    pub const U_LESS_THAN_EQUAL: u16 = 178;
    pub const S_LESS_THAN_EQUAL: u16 = 179;
    pub const F_ORD_EQUAL: u16 = 180;
    pub const F_UNORD_NOT_EQUAL: u16 = 183;
    pub const F_ORD_LESS_THAN: u16 = 184;
    pub const F_ORD_GREATER_THAN: u16 = 186;
    pub const F_ORD_LESS_THAN_EQUAL: u16 = 188;
    pub const F_ORD_GREATER_THAN_EQUAL: u16 = 190;
    pub const SHIFT_RIGHT_LOGICAL: u16 = 194;
    pub const SHIFT_RIGHT_ARITHMETIC: u16 = 195;
    pub const SHIFT_LEFT_LOGICAL: u16 = 196;
    pub const BITWISE_OR: u16 = 197;
    pub const BITWISE_XOR: u16 = 198;
    pub const BITWISE_AND: u16 = 199;
    pub const NOT: u16 = 200;
    pub const CONTROL_BARRIER: u16 = 224;
    pub const ATOMIC_LOAD: u16 = 227;
    pub const ATOMIC_STORE: u16 = 228;
    pub const ATOMIC_I_ADD: u16 = 234;
    pub const LOOP_MERGE: u16 = 246;
    pub const SELECTION_MERGE: u16 = 247;
    pub const LABEL: u16 = 248;
    pub const BRANCH: u16 = 249;
    pub const BRANCH_CONDITIONAL: u16 = 250;
    pub const RETURN: u16 = 253;
    pub const UNREACHABLE: u16 = 255;
}

/// Operand enumerants (SPIR-V specification section 3).
pub mod en {
    // Capability (3.31)
    pub const CAP_SHADER: u32 = 1;
    pub const CAP_DENORM_PRESERVE: u32 = 4464;
    pub const CAP_SIGNED_ZERO_INF_NAN_PRESERVE: u32 = 4466;
    pub const CAP_ROUNDING_MODE_RTE: u32 = 4467;
    // Addressing and memory model (3.4, 3.5)
    pub const ADDRESSING_LOGICAL: u32 = 0;
    pub const MEMORY_GLSL450: u32 = 1;
    // Execution model and modes (3.3, 3.6)
    pub const MODEL_GL_COMPUTE: u32 = 5;
    pub const MODE_LOCAL_SIZE: u32 = 17;
    pub const MODE_DENORM_PRESERVE: u32 = 4459;
    pub const MODE_SIGNED_ZERO_INF_NAN_PRESERVE: u32 = 4461;
    pub const MODE_ROUNDING_MODE_RTE: u32 = 4462;
    // Storage class (3.7)
    pub const SC_INPUT: u32 = 1;
    pub const SC_WORKGROUP: u32 = 4;
    pub const SC_FUNCTION: u32 = 7;
    pub const SC_PUSH_CONSTANT: u32 = 9;
    pub const SC_STORAGE_BUFFER: u32 = 12;
    // Decoration (3.20)
    pub const DEC_BLOCK: u32 = 2;
    pub const DEC_ARRAY_STRIDE: u32 = 6;
    pub const DEC_BUILTIN: u32 = 11;
    pub const DEC_BINDING: u32 = 33;
    pub const DEC_DESCRIPTOR_SET: u32 = 34;
    pub const DEC_OFFSET: u32 = 35;
    pub const DEC_NO_CONTRACTION: u32 = 42;
    // BuiltIn (3.21)
    pub const BUILTIN_WORKGROUP_ID: u32 = 26;
    pub const BUILTIN_LOCAL_INVOCATION_ID: u32 = 27;
    // Scope (3.27)

    pub const SCOPE_DEVICE: u32 = 1;
    pub const SCOPE_WORKGROUP: u32 = 2;
    // Memory semantics (3.25)
    pub const SEM_ACQUIRE: u32 = 0x2;
    pub const SEM_RELEASE: u32 = 0x4;
    pub const SEM_ACQUIRE_RELEASE: u32 = 0x8;
    pub const SEM_SEQ_CST: u32 = 0x10;
    pub const SEM_UNIFORM_MEMORY: u32 = 0x40;
    pub const SEM_WORKGROUP_MEMORY: u32 = 0x100;
}

/// Appends one instruction: the word `(1 + operands) << 16 | opcode`, then the operands.
pub fn inst(out: &mut Vec<u32>, opcode: u16, operands: &[u32]) {
    let n = operands.len() + 1;
    assert!(n <= 0xFFFF, "SPIR-V instruction too long");
    out.push(((n as u32) << 16) | opcode as u32);
    out.extend_from_slice(operands);
}

/// A literal string operand: UTF-8 bytes, a terminating NUL, padded with NULs to a whole
/// number of little-endian words (section 2.2.1).
pub fn string(s: &str) -> Vec<u32> {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
    b.chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// A module under construction, one buffer per section of the logical layout (2.4).
#[derive(Default)]
pub struct Module {
    next_id: u32,
    caps: Vec<u32>,
    entry_points: Vec<u32>,
    exec_modes: Vec<u32>,
    names: Vec<u32>,
    annotations: Vec<u32>,
    /// Types, constants and module-scope variables (one section in 2.4).
    globals: Vec<u32>,
    pub functions: Vec<u32>,
    /// Types and constants by (opcode, operands): each is declared once.
    interned: HashMap<(u16, Vec<u32>), u32>,
    cap_set: Vec<u32>,
    decorated: Vec<(u32, u32, Option<u32>)>,
}

impl Module {
    pub fn new() -> Self {
        Module {
            next_id: 1,
            ..Default::default()
        }
    }

    /// A fresh result id. Ids start at 1; the header's bound is one past the largest.
    pub fn id(&mut self) -> u32 {
        let i = self.next_id;
        self.next_id += 1;
        i
    }

    pub fn capability(&mut self, c: u32) {
        if !self.cap_set.contains(&c) {
            self.cap_set.push(c);
            inst(&mut self.caps, op::CAPABILITY, &[c]);
        }
    }

    pub fn entry_point(&mut self, func: u32, name: &str, interface: &[u32]) {
        let mut ops = vec![en::MODEL_GL_COMPUTE, func];
        ops.extend(string(name));
        ops.extend_from_slice(interface);
        inst(&mut self.entry_points, op::ENTRY_POINT, &ops);
    }

    pub fn execution_mode(&mut self, func: u32, mode: u32, args: &[u32]) {
        let mut ops = vec![func, mode];
        ops.extend_from_slice(args);
        inst(&mut self.exec_modes, op::EXECUTION_MODE, &ops);
    }

    pub fn name(&mut self, id: u32, name: &str) {
        let mut ops = vec![id];
        ops.extend(string(name));
        inst(&mut self.names, op::NAME, &ops);
    }

    /// `OpDecorate`, once per (id, decoration): a second identical request is ignored, so
    /// a shared type is never decorated twice.
    pub fn decorate(&mut self, id: u32, dec: u32, args: &[u32]) {
        if self.decorated.contains(&(id, dec, None)) {
            return;
        }
        self.decorated.push((id, dec, None));
        let mut ops = vec![id, dec];
        ops.extend_from_slice(args);
        inst(&mut self.annotations, op::DECORATE, &ops);
    }

    pub fn member_decorate(&mut self, id: u32, member: u32, dec: u32, args: &[u32]) {
        if self.decorated.contains(&(id, dec, Some(member))) {
            return;
        }
        self.decorated.push((id, dec, Some(member)));
        let mut ops = vec![id, member, dec];
        ops.extend_from_slice(args);
        inst(&mut self.annotations, op::MEMBER_DECORATE, &ops);
    }

    /// A type or constant declared once: the same (opcode, operands) gives the same id.
    fn intern(&mut self, opcode: u16, operands: Vec<u32>, result_type: Option<u32>) -> u32 {
        let key = (
            opcode,
            result_type.into_iter().chain(operands.clone()).collect(),
        );
        if let Some(&id) = self.interned.get(&key) {
            return id;
        }
        let id = self.id();
        let mut ops: Vec<u32> = result_type.into_iter().collect();
        ops.push(id);
        ops.extend(operands);
        inst(&mut self.globals, opcode, &ops);
        self.interned.insert(key, id);
        id
    }

    pub fn ty_void(&mut self) -> u32 {
        self.intern(op::TYPE_VOID, vec![], None)
    }
    pub fn ty_bool(&mut self) -> u32 {
        self.intern(op::TYPE_BOOL, vec![], None)
    }
    /// `OpTypeInt 32 0`: IR `u32`, and every index, scope and semantics operand.
    pub fn ty_u32(&mut self) -> u32 {
        self.intern(op::TYPE_INT, vec![32, 0], None)
    }
    /// `OpTypeInt 32 1`: IR `i32`, the form shader compilers emit. It does not avoid the
    /// NVIDIA 580.178.04 `OpSRem` defect, which shows on either signedness (ADR-0027
    /// decision 6).
    pub fn ty_i32(&mut self) -> u32 {
        self.intern(op::TYPE_INT, vec![32, 1], None)
    }
    pub fn ty_f32(&mut self) -> u32 {
        self.intern(op::TYPE_FLOAT, vec![32], None)
    }
    pub fn ty_vec(&mut self, elem: u32, n: u32) -> u32 {
        self.intern(op::TYPE_VECTOR, vec![elem, n], None)
    }
    pub fn ty_array(&mut self, elem: u32, len: u32) -> u32 {
        let u = self.ty_u32();
        let n = self.const_u32(u, len);
        self.intern(op::TYPE_ARRAY, vec![elem, n], None)
    }
    pub fn ty_runtime_array(&mut self, elem: u32) -> u32 {
        self.intern(op::TYPE_RUNTIME_ARRAY, vec![elem], None)
    }
    pub fn ty_struct(&mut self, members: &[u32]) -> u32 {
        self.intern(op::TYPE_STRUCT, members.to_vec(), None)
    }
    pub fn ty_ptr(&mut self, class: u32, pointee: u32) -> u32 {
        self.intern(op::TYPE_POINTER, vec![class, pointee], None)
    }
    pub fn ty_fn(&mut self, ret: u32, params: &[u32]) -> u32 {
        let mut ops = vec![ret];
        ops.extend_from_slice(params);
        self.intern(op::TYPE_FUNCTION, ops, None)
    }
    /// A 32-bit scalar constant of type `ty` with these bits.
    pub fn const_u32(&mut self, ty: u32, bits: u32) -> u32 {
        self.intern(op::CONSTANT, vec![bits], Some(ty))
    }
    pub fn const_bool(&mut self, v: bool) -> u32 {
        let b = self.ty_bool();
        let o = if v {
            op::CONSTANT_TRUE
        } else {
            op::CONSTANT_FALSE
        };
        self.intern(o, vec![], Some(b))
    }

    /// `OpConstantNull` of `ty`: the zero value of a scalar or an array.
    pub fn const_null(&mut self, ty: u32) -> u32 {
        self.intern(op::CONSTANT_NULL, vec![], Some(ty))
    }

    /// A module-scope `OpVariable` (never interned: each is its own object).
    pub fn global_var(&mut self, ptr_ty: u32, class: u32) -> u32 {
        let id = self.id();
        inst(&mut self.globals, op::VARIABLE, &[ptr_ty, id, class]);
        id
    }

    /// The finished binary: the header (magic, version, generator 0, bound, schema 0), then
    /// the sections in the order of 2.4.
    pub fn finish(self) -> Vec<u32> {
        let mut w = vec![MAGIC, VERSION_1_5, 0, self.next_id, 0];
        w.extend(self.caps);
        let mut mm = Vec::new();
        inst(
            &mut mm,
            op::MEMORY_MODEL,
            &[en::ADDRESSING_LOGICAL, en::MEMORY_GLSL450],
        );
        w.extend(mm);
        w.extend(self.entry_points);
        w.extend(self.exec_modes);
        w.extend(self.names);
        w.extend(self.annotations);
        w.extend(self.globals);
        w.extend(self.functions);
        w
    }
}

/// The module's words as little-endian bytes (the byte order of a `.spv` file).
pub fn to_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// One decoded instruction: opcode and operands (for tests and checks).
#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    pub opcode: u16,
    pub operands: Vec<u32>,
}

/// Splits a module into its header and instructions; `Err` on a malformed word count.
pub fn decode(words: &[u32]) -> Result<([u32; 5], Vec<Decoded>), String> {
    if words.len() < 5 {
        return Err("shorter than the header".into());
    }
    let header = [words[0], words[1], words[2], words[3], words[4]];
    let mut out = Vec::new();
    let mut i = 5;
    while i < words.len() {
        let n = (words[i] >> 16) as usize;
        if n == 0 || i + n > words.len() {
            return Err(format!("bad word count {n} at word {i}"));
        }
        out.push(Decoded {
            opcode: (words[i] & 0xFFFF) as u16,
            operands: words[i + 1..i + n].to_vec(),
        });
        i += n;
    }
    Ok((header, out))
}
