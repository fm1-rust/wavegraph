//! Bind the 808's WGL note outlets to its Rust voices.

fn main() -> std::io::Result<()> {
    wavegraph_compiler::build::note_bindings("tr808.wg")
}
