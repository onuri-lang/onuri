//! The A4 negative variants of the NativeActivity L1 litmus, shared by
//! `interp/tests/android_l1_activity.rs` and `cg-a64/tests/android_so.rs`.

const L1: &str = include_str!("../../../litmus/android/l1-activity.onu");

/// The A4 negative variants: each fails with a message naming the rule.
pub const A4_BREACHES: [(&str, &str, &str); 3] = [
    // Without the destructor the reference taken for a frame is never released.
    (
        "#[drop(release)] resource struct",
        "resource struct",
        "onNativeWindowDestroyed",
    ),
    // The queue stays attached past onInputQueueDestroyed.
    (
        "    unsafe { AInputQueue_detachLooper(queue); }\n",
        "",
        "still attached",
    ),
    // A pixel pointer kept from an earlier frame is written after its window was destroyed:
    // the second resume writes to freed C memory.
    (
        "    RESUMED = true;\n    draw();",
        "    RESUMED = true;\n    if LAST_BITS != 0 { unsafe { Volatile<u32>::at(LAST_BITS).write(0u32); } }\n    draw();",
        "freed",
    ),
];

/// The source of an A4 breach (the third keeps the last frame's pixel pointer).
pub fn breach(k: usize) -> String {
    let (from, to, _) = A4_BREACHES[k];
    let mut s = L1.replace(from, to);
    if k == 2 {
        s = s
            .replace(
                "global var COLOR: u32 = 0;",
                "global var COLOR: u32 = 0;\nglobal var LAST_BITS: u64 = 0;",
            )
            .replace(
                "    let c = rgba(COLOR);",
                "    LAST_BITS = b.bits;\n    let c = rgba(COLOR);",
            );
    }
    assert_ne!(s, L1);
    s
}
