//! Embed the desktop boot screen, model lettering and Windows application icon.

use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/icon/wavegraph-dj.rc");
        println!("cargo:rerun-if-changed=assets/icon/wavegraph-dj.ico");
        embed_resource::compile_for(
            "assets/icon/wavegraph-dj.rc",
            ["wavegraph-dj"],
            embed_resource::ParamsIncludeDirs(["assets/icon"]),
        )
        .manifest_required()
        .expect("compile the WaveGraph DJ icon resource");
    }
    wavegraph_ui::splash::build::write(&out, "DJ", env!("CARGO_PKG_VERSION"), "Loading decks…")
        .expect("write splash artwork");
    let wavegraph = wavegraph_ui::lettering::RACK_WORDMARK;
    // Continue the rack outline with a squared D and J on its cap line.
    let mark = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 166 21">
        <title>WaveGraph DJ</title><path d="{wavegraph}"/>
        <path fill-rule="evenodd" d="M139 2h8q6 0 6 6v2.5q0 6-6 6h-8z
        M141.5 4.5v9.5h5.5q3.5 0 3.5-3.5V8q0-3.5-3.5-3.5z
        M162.5 2h2.5v10q0 4.5-4.5 4.5h-6v-2.5h6q2 0 2-2z"/></svg>"#
    );
    fs::write(out.join("wordmark.svg"), mark).expect("write rack wordmark");
}
