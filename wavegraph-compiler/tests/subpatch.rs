//! The same scoped ports lower to signal buses or to static MIDI dispatch.

use wavegraph_compiler::{NodeSpec, compile, compile_note_patch};

fn catalog(kind: &str) -> Option<NodeSpec> {
    (kind == "osc").then_some(NodeSpec {
        inputs: &[],
        outputs: &["audio.left"],
    })
}

#[test]
fn instances_get_private_state_and_compile_to_the_hand_wired_schedule() {
    let hierarchical = "node a Voice
node b Voice
node master Pair
connect a.dry master.left
connect b.dry master.right
output left master.sum
output right b.dry
patch Voice
    node source osc
    outlet dry source.audio.left
end
patch Pair
    inlet left
    inlet right
    node trim Half
    connect left.out trim.in
    mix sum trim.out right.out
    outlet sum sum.out
end
patch Half
    inlet in
    gain trim in.out 64
    outlet out trim.out
end";
    let direct = "node a osc
node b osc
gain half a.audio.left 64
mix sum half.out b.audio.left
output left sum.out
output right b.audio.left";
    let graph = compile(hierarchical, catalog).expect("nested signal patch");
    let flat = compile(direct, catalog).expect("hand-wired reference");
    assert_eq!(graph.bytecode, flat.bytecode);
    assert_eq!(graph.outputs, flat.outputs);
    assert_eq!(
        graph
            .nodes
            .iter()
            .map(|n| n.alias.as_str())
            .collect::<Vec<_>>(),
        ["a.source", "b.source"]
    );
}

#[test]
fn note_filters_compose_and_layer_in_public_outlet_order() {
    let graph = compile_note_patch(
        "patch Keys
        inlet note
        outlet selected note.out keys=36,35,40
    end
    patch Pair
        inlet source
        node keys Keys
        connect source.out keys.note
        outlet out keys.selected keys=35,36,42
    end
    inlet midi
    node low Pair
    node layer Keys
    connect midi.out layer.note
    connect midi.out low.source
    outlet kick low.out
    outlet attack layer.selected keys=36
    outlet thru midi.out",
    )
    .expect("note patch");
    assert_eq!(
        graph.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(),
        ["kick", "attack", "thru"]
    );
    assert_eq!(graph[0].keys, [35, 36]);
    assert_eq!(graph[1].keys, [36]);
    assert_eq!(graph[2].keys, (0..128).collect::<Vec<_>>());
}

#[test]
fn malformed_boundaries_and_recursive_instances_report_the_source_line() {
    for (patch, line, needle) in [
        (
            "patch A\nnode b B\nend\npatch B\nnode a A\nend\nnode root A",
            5,
            "recursive",
        ),
        (
            "patch A\ninlet x\noutlet out x.out\nend\nnode a A",
            2,
            "unconnected inlet",
        ),
        (
            "patch A\ninlet x\noutlet out x.out\nend\nnode a A\nconnect a.out a.x",
            3,
            "cycle",
        ),
        (
            "patch A\nnode v osc\noutlet out v.missing\nend\nnode a A",
            3,
            "outlet",
        ),
        (
            "patch A\ninlet a\ninlet a\nend\nnode inst A",
            3,
            "duplicate object",
        ),
        (
            "patch A\noutput left bad.out\nend\nnode a A",
            2,
            "physical outputs",
        ),
        ("patch A", 1, "missing end"),
        ("end", 1, "outside"),
        ("patch A\nend\npatch A\nend", 3, "duplicate patch"),
        ("patch A\nend\nnode a A ch=10", 3, "constructor options"),
    ] {
        let err = compile(patch, catalog).expect_err("invalid subpatch");
        assert_eq!(err.line, line, "{patch}: {err}");
        assert!(err.message.contains(needle), "{patch}: {err}");
    }
    for (patch, line) in [
        ("inlet midi\noutlet kick midi.out keys=128", 2),
        ("inlet midi\noutlet kick midi.out keys=36,36", 2),
        ("inlet midi\noutlet kick midi.missing keys=36", 2),
        (
            "inlet midi\noutlet kick midi.out keys=36\noutlet kick midi.out",
            3,
        ),
        ("inlet midi\nnode voice osc\noutlet kick midi.out", 2),
    ] {
        assert_eq!(
            compile_note_patch(patch)
                .expect_err("invalid note patch")
                .line,
            line
        );
    }
}
