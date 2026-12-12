//! Exercise file-based compilation with a shared graph and a separate output routing.
#![cfg(feature = "build")]

use std::{env, fs, io, process};
use wavegraph_compiler::{NodeSpec, build, compile};

#[test]
fn file_boundaries_preserve_wiring_and_diagnostic_lines() -> io::Result<()> {
    let dir = env::temp_dir().join(format!("wavegraph-wgl-build-{}", process::id()));
    fs::create_dir(&dir)?;
    let graph = dir.join("graph.wg");
    let route = dir.join("route.wg");
    let ports = |kind: &str| {
        (kind == "input").then_some(NodeSpec {
            inputs: &[],
            outputs: &["left", "right"],
        })
    };

    let common = "node src input gain=1\r\n# no trailing newline";
    let stereo = "\r\noutput left src.right\r\noutput right src.left\r\n";
    fs::write(&graph, common)?;
    fs::write(&route, stereo)?;
    let compiled = build::compile([&graph, &route], ports)?;
    let expected = compile(&format!("{common}\n{stereo}"), ports).map_err(io::Error::other)?;
    assert_eq!(compiled, expected);
    assert_eq!(compiled.outputs, [1, 0]);

    fs::write(&route, "\noutput left src.missing\noutput right src.left")?;
    let error = build::compile([&graph, &route], ports).expect_err("unknown input outlet");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(
        error
            .to_string()
            .contains(&format!("{}: line 2:", route.display()))
    );
    fs::remove_dir_all(dir)
}
