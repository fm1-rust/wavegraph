//! Compile the FM-1's two output routings for the native processors bound by the firmware.

use std::{fs, path::Path};
use wavegraph_compiler::{NodeSpec, build};

fn signal_ports(kind: &str) -> Option<NodeSpec> {
    Some(match kind {
        "channel" => NodeSpec {
            inputs: &[],
            outputs: &["out", "aux"],
        },
        "inserts" => NodeSpec {
            inputs: &["ch1", "aux1", "ch2", "aux2", "ch3", "aux3", "ch4", "aux4"],
            outputs: &["strip1", "strip2", "strip3", "strip4", "side", "scope"],
        },
        "mixer" => NodeSpec {
            inputs: &["ch1", "ch2", "ch3", "ch4"],
            outputs: &["dry", "reverbSend", "delaySend"],
        },
        "reverb" | "delay" => NodeSpec {
            inputs: &["in"],
            outputs: &["out"],
        },
        "master" => NodeSpec {
            inputs: &[
                "dry", "reverb", "delay", "acid1", "acid2", "acid3", "acid4", "side",
            ],
            outputs: &["left", "right"],
        },
        _ => return None,
    })
}

pub(super) fn compile_routes(out: &Path) {
    println!("cargo:rerun-if-changed=assets/rack.rs");
    let outputs = ["full", "half"].map(|mode| {
        let output = format!("assets/rack/{mode}.wg");
        let patch = build::compile(["assets/rack/graph.wg", &output], signal_ports)
            .expect("compile FM-1 rack");
        let bindings: Vec<_> = patch
            .nodes
            .iter()
            .map(|node| {
                assert!(
                    node.options.is_empty(),
                    "unexpected options for {}",
                    node.alias
                );
                (node.alias.as_str(), node.kind.as_str())
            })
            .collect();
        // CALL uses the index in the native processor array assembled on the DSP core.
        assert_eq!(
            bindings,
            [
                ("ch1", "channel"),
                ("ch2", "channel"),
                ("ch3", "channel"),
                ("ch4", "channel"),
                ("mixer", "mixer"),
                ("reverb", "reverb"),
                ("delay", "delay"),
                ("inserts", "inserts"),
                ("master", "master"),
            ],
            "FM-1 native processor binding order"
        );
        patch
            .write_bytecode(format!("rack-{mode}.wgb"))
            .expect("write rack bytecode");
        patch.outputs
    });
    fs::write(out.join("rack-outputs.rs"), format!("{outputs:?}"))
        .expect("write stereo output buses");
}
