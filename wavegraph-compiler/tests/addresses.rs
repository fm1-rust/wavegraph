//! Instance IDs and local aliases share a cable grammar and a signal schedule.

use wavegraph_compiler::{Endpoint, NodeSpec, compile};

fn catalog(kind: &str) -> Option<NodeSpec> {
    match kind {
        "super_saw" => Some(NodeSpec {
            inputs: &[],
            outputs: &["audio.left", "audio.right"],
        }),
        "strip" => Some(NodeSpec {
            inputs: &["in"],
            outputs: &["out"],
        }),
        _ => None,
    }
}

#[test]
fn the_second_component_determines_the_target_without_a_catalog() {
    for (text, target, port) in [
        ("acid.out", "acid", "out"),
        ("tb303_1.audio.left", "tb303_1", "audio.left"),
        ("tb303.1.audio.left", "tb303.1", "audio.left"),
        (
            "super_saw.4294967295.A.b_3",
            "super_saw.4294967295",
            "A.b_3",
        ),
    ] {
        assert_eq!(Endpoint::parse(text), Some(Endpoint { target, port }));
    }
    for text in [
        "a",
        "a.1",
        "a.0.out",
        "a.01.out",
        "a.4294967296.out",
        "a.-1.out",
        "a.1x.out",
        "a.1.2.out",
        "a.out.2",
        "a..out",
        "a.1.",
        "a.out.",
        "_a.out",
        "a._out",
        "a.é",
        "a.1.a-b",
        "a.out extra",
    ] {
        assert_eq!(Endpoint::parse(text), None, "{text}");
        let source = format!("node a super_saw\noutput left {text}\noutput right a.audio.right");
        let error = compile(&source, catalog).expect_err("malformed source");
        assert_eq!(error.line, 2, "{error}");
        assert!(error.message.contains("column"), "{error}");
    }
}

#[test]
fn forward_references_on_both_ends_preserve_the_program() {
    let source = "output left strip.2.out
output right super_saw.1.audio.right
connect sum.out strip.2.in
gain half super_saw.1.audio.left 64
mix sum half.out super_saw.1.audio.right
node channel strip instance=strip.2
node lead super_saw instance=super_saw.1";
    let aliases = source
        .replace("strip.2.", "channel.")
        .replace("super_saw.1.", "lead.");
    let direct = compile(source, catalog).expect("dotted addresses");
    assert_eq!(direct, compile(&aliases, catalog).expect("aliases"));
    assert_eq!(direct.nodes[1].instance(), Some("super_saw.1"));
}

#[test]
fn aliases_and_instances_never_shadow_each_other() {
    let source = "node super_saw super_saw
node super_saw_1 super_saw
node voice super_saw instance=super_saw_1
output left super_saw.1.audio.left
output right super_saw_1.audio.left";
    let graph = compile(source, catalog).expect("three distinct objects");
    assert_eq!(graph.nodes[2].instance(), Some("super_saw.1"));
    assert_eq!(graph.outputs, [4, 2]);
    let error = compile(&source.replace("super_saw.1.", "super_saw.2."), catalog)
        .expect_err("no such instance");
    assert_eq!(error.line, 4);
    assert!(error.message.contains("super_saw.2"), "{error}");
}

#[test]
fn bad_declarations_fail_even_when_the_id_is_unused() {
    for (declaration, reason) in [
        ("instance=super_saw_1", "duplicate instance"),
        ("instance=strip.2", "strip.2"),
        ("instance=super_saw.02", "super_saw.02"),
        (
            "instance=super_saw.2 instance=super_saw.3",
            "duplicate 'instance'",
        ),
    ] {
        let source =
            format!("node a super_saw instance=super_saw.1\nnode b super_saw {declaration}");
        let error = compile(&source, catalog).expect_err("bad ID");
        assert_eq!(error.line, 2);
        assert!(error.message.contains(reason), "{error}");
    }
}

#[test]
fn an_instance_is_visible_only_inside_its_patch() {
    let source = "node kit Voice
output left kit.dry
output right kit.dry
patch Voice
    outlet dry super_saw.1.audio.left
    node lead super_saw instance=super_saw.1
end";
    let graph = compile(source, catalog).expect("public outlet");
    assert_eq!(graph.nodes[0].alias, "kit.lead");
    for private in ["super_saw.1.audio.left", "kit.lead.audio.left"] {
        let error =
            compile(&source.replace("kit.dry", private), catalog).expect_err("private target");
        assert_eq!(error.line, 2, "{error}");
    }
    let error = compile(&format!("{source}\nnode other Voice"), catalog)
        .expect_err("two instances would claim the same project ID");
    assert!(error.message.contains("duplicate instance"), "{error}");
}
