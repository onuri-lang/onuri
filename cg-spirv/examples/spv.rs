//! Writes the SPIR-V module of an IR file: `cargo run -p cg-spirv --example spv -- in.oir out.spv [x y]`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let src = std::fs::read_to_string(&a[1]).unwrap();
    let m = onuri_interp::parse::parse(&src).unwrap_or_else(|e| panic!("{}", e.to_json()));
    let size = if a.len() > 4 {
        [a[3].parse().unwrap(), a[4].parse().unwrap()]
    } else {
        [4, 1]
    };
    match cg_spirv::lower(
        &m,
        &cg_spirv::Options {
            local_size: size,
            ..Default::default()
        },
    ) {
        Ok(w) => std::fs::write(&a[2], cg_spirv::spirv::to_bytes(&w)).unwrap(),
        Err(e) => {
            eprintln!("{}", e.to_json());
            std::process::exit(1)
        }
    }
}
