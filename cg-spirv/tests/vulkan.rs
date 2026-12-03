//! The GPU oracle (ADR-0025 5b, 5c): every corpus kernel runs on a Vulkan device through the
//! test-only host and on the interpreter, and the buffers must be equal (integers exactly,
//! floats bit for bit after NaN canonicalisation).
//!
//! Runs when `ONURI_VULKAN=1` or `ONURI_VK_ICD` is set; `ONURI_VK_ICD` names the ICD file and
//! is passed to the loader as `VK_DRIVER_FILES` (ADR-0025 decision 8). Prints the device
//! record and a fixed pass line, or a "skipped" line. One test function in this binary, so no
//! other thread reads the environment while it is set.

mod common;
#[path = "common/vk.rs"]
mod vk;

use common::corpus::{A, corpus, matmul_case, matmul_ref};
use common::{compare, interp, lower_case};

#[test]
fn vulkan_oracle() {
    let icd = std::env::var("ONURI_VK_ICD").ok().filter(|s| !s.is_empty());
    let on = std::env::var("ONURI_VULKAN").is_ok_and(|v| v == "1");
    if icd.is_none() && !on {
        println!("\ncg-spirv vulkan oracle: skipped (ONURI_VULKAN and ONURI_VK_ICD not set)");
        return;
    }
    if let Some(icd) = &icd {
        // SAFETY: the only test of this binary; nothing else reads the environment now.
        unsafe { std::env::set_var("VK_DRIVER_FILES", icd) };
    }
    let dev = vk::Vk::new().unwrap_or_else(|e| panic!("Vulkan: {e}"));
    let i = &dev.info;
    println!(
        "\ncg-spirv device: {} | driver {} ({}) raw {:#x} | Vulkan {}",
        i.name, i.driver_name, i.driver_info, i.driver_version_raw, i.api_version
    );
    println!(
        "cg-spirv device bits: shaderSignedZeroInfNanPreserveFloat32={} shaderRoundingModeRTEFloat32={} shaderDenormPreserveFloat32={} shaderBufferFloat32AtomicAdd={}",
        i.signed_zero_inf_nan_preserve_f32 as u8,
        i.rounding_mode_rte_f32 as u8,
        i.denorm_preserve_f32 as u8,
        i.buffer_float32_atomic_add as u8
    );
    let mut passed = 0;
    let mut unsupported = Vec::new();
    for c in corpus() {
        let words = lower_case(&c);
        let uses_float = common::buffer_types(&c)
            .iter()
            .any(|t| matches!(t, onuri_interp::ir::Ty::Float { .. }));
        if uses_float && !i.float_ok() {
            // ADR-0025 decision 5: recorded as unsupported for float kernels, never run.
            unsupported.push(c.name.clone());
            continue;
        }
        let want = interp(&c).unwrap_or_else(|e| panic!("{}: interpreter: {e}", c.name));
        let args: Vec<vk::Arg> = c
            .args
            .iter()
            .map(|a| match a {
                A::Buf(w) => vk::Arg::Buf(w.clone()),
                A::Scalar(v) => vk::Arg::Scalar(*v),
            })
            .collect();
        let got = dev
            .run(&words, c.kernel, &args, c.groups)
            .unwrap_or_else(|e| panic!("{}: device: {e}", c.name));
        if let Err(e) = compare(&c, &want, &got) {
            panic!("{e}");
        }
        println!(
            "cg-spirv vulkan case {}: PASS ({} words)",
            c.name,
            words.len()
        );
        passed += 1;
    }
    // L1's i32 variant at 1024^3 on the device only, against a test-side reference that adds
    // in the kernel's order (checked equal to the interpreter at the corpus sizes above).
    let big = matmul_case(1024, 1024, 1024);
    let (A::Buf(a), A::Buf(b)) = (&big.args[0], &big.args[1]) else {
        unreachable!()
    };
    let want = matmul_ref(a, b, 1024, 1024, 1024);
    let small = matmul_case(64, 64, 64);
    let (A::Buf(sa), A::Buf(sb)) = (&small.args[0], &small.args[1]) else {
        unreachable!()
    };
    assert_eq!(
        interp(&small).unwrap()[2],
        matmul_ref(sa, sb, 64, 64, 64),
        "the test-side reference disagrees with the interpreter"
    );
    let args: Vec<vk::Arg> = big
        .args
        .iter()
        .map(|a| match a {
            A::Buf(w) => vk::Arg::Buf(w.clone()),
            A::Scalar(v) => vk::Arg::Scalar(*v),
        })
        .collect();
    let t = std::time::Instant::now();
    let got = dev
        .run(&lower_case(&big), big.kernel, &args, big.groups)
        .unwrap_or_else(|e| panic!("{}: device: {e}", big.name));
    let secs = t.elapsed().as_secs_f64();
    assert!(
        got[2] == want,
        "{}: device result differs from the reference",
        big.name
    );
    println!(
        "cg-spirv vulkan case {}: PASS ({secs:.2} s including setup)",
        big.name
    );
    passed += 1;
    // The driver defect that made cg-spirv lower a signed remainder without `OpSRem`
    // (ADR-0027): a minimal module, reported, not gated.
    let xs: Vec<i32> = vec![46, -46, 7, -7, i32::MIN, i32::MAX, 0, 1];
    let want: Vec<u32> = xs.iter().map(|x| x.wrapping_rem(-3) as u32).collect();
    let probe = srem_probe();
    if let Some(r) = common::spirv_val("srem_probe", &probe) {
        r.unwrap();
    }
    let got = dev
        .run(
            &probe,
            "probe",
            &[
                vk::Arg::Buf(xs.iter().map(|&x| x as u32).collect()),
                vk::Arg::Buf(vec![0; 8]),
            ],
            [1, 1],
        )
        .unwrap();
    if got[1] == want {
        println!("cg-spirv probe OpSRem by constant -3: matches");
    } else {
        println!(
            "cg-spirv probe OpSRem by constant -3: DIFFERS: inputs {xs:?}, want {:?}, got {:?}",
            want.iter().map(|&w| w as i32).collect::<Vec<_>>(),
            got[1].iter().map(|&w| w as i32).collect::<Vec<_>>()
        );
    }
    if !unsupported.is_empty() {
        println!(
            "cg-spirv vulkan unsupported (float controls): {}",
            unsupported.join(", ")
        );
    }
    println!("cg-spirv vulkan oracle ({}): {passed} kernels PASS", i.name);
}

/// `out[i] = in[i] srem -3` for the 8 invocations of one workgroup, with `OpSRem` on
/// `OpTypeInt 32 1`, written with cg-spirv's module writer.
fn srem_probe() -> Vec<u32> {
    use cg_spirv::spirv::{Module, en, inst, op};
    let mut m = Module::new();
    m.capability(en::CAP_SHADER);
    let (i32t, u32t) = (m.ty_i32(), m.ty_u32());
    let arr = m.ty_runtime_array(i32t);
    m.decorate(arr, en::DEC_ARRAY_STRIDE, &[4]);
    let st = m.ty_struct(&[arr]);
    m.decorate(st, en::DEC_BLOCK, &[]);
    m.member_decorate(st, 0, en::DEC_OFFSET, &[0]);
    let pst = m.ty_ptr(en::SC_STORAGE_BUFFER, st);
    let vin = m.global_var(pst, en::SC_STORAGE_BUFFER);
    let vout = m.global_var(pst, en::SC_STORAGE_BUFFER);
    for (v, b) in [(vin, 0), (vout, 1)] {
        m.decorate(v, en::DEC_DESCRIPTOR_SET, &[0]);
        m.decorate(v, en::DEC_BINDING, &[b]);
    }
    let v3 = m.ty_vec(u32t, 3);
    let pin = m.ty_ptr(en::SC_INPUT, v3);
    let lid = m.global_var(pin, en::SC_INPUT);
    m.decorate(lid, en::DEC_BUILTIN, &[en::BUILTIN_LOCAL_INVOCATION_ID]);
    let void = m.ty_void();
    let fnty = m.ty_fn(void, &[]);
    let pe = m.ty_ptr(en::SC_STORAGE_BUFFER, i32t);
    let c0 = m.const_u32(u32t, 0);
    let cm3 = m.const_u32(i32t, -3i32 as u32);
    let ids: Vec<u32> = (0..9).map(|_| m.id()).collect();
    let [f, l, v, x, pa, a, r, po, _] = ids[..] else {
        unreachable!()
    };
    let mut c = Vec::new();
    inst(&mut c, op::FUNCTION, &[void, f, 0, fnty]);
    inst(&mut c, op::LABEL, &[l]);
    inst(&mut c, op::LOAD, &[v3, v, lid]);
    inst(&mut c, op::COMPOSITE_EXTRACT, &[u32t, x, v, 0]);
    inst(&mut c, op::ACCESS_CHAIN, &[pe, pa, vin, c0, x]);
    inst(&mut c, op::LOAD, &[i32t, a, pa]);
    inst(&mut c, op::S_REM, &[i32t, r, a, cm3]);
    inst(&mut c, op::ACCESS_CHAIN, &[pe, po, vout, c0, x]);
    inst(&mut c, op::STORE, &[po, r]);
    inst(&mut c, op::RETURN, &[]);
    inst(&mut c, op::FUNCTION_END, &[]);
    m.functions.extend(c);
    m.entry_point(f, "probe", &[vin, vout, lid]);
    m.execution_mode(f, en::MODE_LOCAL_SIZE, &[8, 1, 1]);
    m.finish()
}
