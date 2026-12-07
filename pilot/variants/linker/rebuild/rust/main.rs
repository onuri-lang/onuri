//! linker: assembles the object files of the input, links them, and outputs the image and the
//! map of global symbols, or the errors.

mod directive;
mod error;
mod layout;
mod object;
mod reloc;
mod symbols;

use error::{LinkError, pairs, report};
use layout::{Layout, MAX_IMAGE};

/// Everything the program outputs.
fn run(words: Vec<u32>) -> Vec<u32> {
    let program = match object::assemble(words) {
        Ok(p) => p,
        Err(stop) => return report(&[(stop.error.code(), stop.pos)]),
    };
    let objects = &program.objects;
    let errors = symbols::check(objects, &program.table);
    if !errors.is_empty() {
        return report(&pairs(&errors));
    }
    let layout = Layout::new(program.base, objects);
    if layout.image_size() > MAX_IMAGE {
        return report(&pairs(&[LinkError::TooBig(layout.image_size())]));
    }
    let image = match reloc::link(objects, &program.table, &layout) {
        Ok(image) => image,
        Err(errors) => return report(&pairs(&errors)),
    };
    let mut out = vec![0, image.len() as u32];
    out.extend(image);
    out.extend(layout.first);
    out.push(layout.end);
    let map = layout.symbol_map(&program.table);
    out.push(map.len() as u32);
    for (addr, sym) in map {
        out.push(sym);
        out.push(addr);
    }
    out
}

fn main() {
    let n = host::input_len();
    let words: Vec<u32> = (0..n).map(host::input).collect();
    for v in run(words) {
        host::output(v);
    }
}
