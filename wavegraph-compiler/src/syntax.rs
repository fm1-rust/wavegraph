//! Parse one physical line of WaveGraph Language. Native option values and
//! port names borrow their spelling from the source for the host's catalog.

use super::CompileError;
use alloc::{format, vec, vec::Vec};
use wavegraph_core::InstrumentId;

/// A WGL endpoint, before resolving it in the enclosing patch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Endpoint<'a> {
    /// A local alias such as `acid` or an explicit instance ID such as `tb303.1`.
    pub target: &'a str,
    /// The complete public port name, including any dots.
    pub port: &'a str,
}

impl<'a> Endpoint<'a> {
    /// Parse a complete endpoint using the same grammar as a cable.
    #[must_use]
    pub fn parse(text: &'a str) -> Option<Self> {
        wgl::endpoint(text).ok()
    }
}

pub(super) fn valid_port(text: &str) -> bool {
    wgl::port(text).is_ok()
}

#[derive(Debug)]
pub(super) enum Statement<'a> {
    Patch(&'a str),
    End,
    Inlet(&'a str),
    Outlet {
        name: &'a str,
        from: Endpoint<'a>,
        keys: Option<Vec<u8>>,
    },
    Node {
        alias: &'a str,
        kind: &'a str,
        options: Vec<(&'a str, &'a str)>,
    },
    Connect {
        from: Endpoint<'a>,
        to: Endpoint<'a>,
    },
    Gain {
        alias: &'a str,
        from: Endpoint<'a>,
        level: u8,
    },
    Mix {
        alias: &'a str,
        left: Endpoint<'a>,
        right: Endpoint<'a>,
    },
    Output {
        side: &'a str,
        from: Endpoint<'a>,
    },
}

peg::parser! {
    grammar wgl() for str {
        rule space() = quiet!{[c if c.is_whitespace()]}
        rule gap() = quiet!{space()+} / expected!("whitespace")
        rule boundary() = &(space() / "#" / ![_])
        rule word() -> &'input str
            = quiet!{$([c if !c.is_whitespace() && c != '#']+)} / expected!("word")
        rule name() -> &'input str
            = $(['a'..='z' | 'A'..='Z'] ['a'..='z' | 'A'..='Z' | '0'..='9' | '_']*)
        rule alias() -> &'input str
            = quiet!{a:name() boundary() { a }} / expected!("object alias")
        pub rule port() -> &'input str
            = $(name() ("." name())*)
        rule instance() -> &'input str
            = id:$(name() "." ['0'..='9']+) {?
                InstrumentId::parse(id).map(|_| id).ok_or("instance ID")
            }
        pub rule endpoint() -> Endpoint<'input>
            = quiet!{target:(instance() / name()) "." port:port() boundary() { Endpoint { target, port } }}
              / expected!("alias.port or kind.number.port")
        rule option() -> (&'input str, &'input str)
            = quiet!{
                key:$([c if !c.is_whitespace() && c != '#' && c != '=']+) "=" value:word()
                { (key, value) }
              } / expected!("key=value")
        rule level() -> u8
            = quiet!{n:word() {? n.parse().map_err(|_| "gain level") }}
              / expected!("gain level from 0 to 255 (128 is unity)")
        rule side() -> &'input str
            = quiet!{s:$("left" / "right") boundary() { s }} / expected!("left or right")
        rule key() -> u8
            = n:$(['0'..='9']+) {? n.parse::<u8>().ok().filter(|&n| n < 128).ok_or("MIDI key 0..127") }
        rule interface() -> Statement<'input>
            = "patch" gap() name:alias() { Statement::Patch(name) }
            / "end" boundary() { Statement::End }
            / "inlet" gap() name:alias() { Statement::Inlet(name) }
            / "outlet" gap() name:alias() gap() from:endpoint()
              keys:(gap() "keys=" list:(key() ++ ",") { list })?
              { Statement::Outlet { name, from, keys } }

        rule node() -> Statement<'input>
            = "node" boundary() gap() alias:alias() gap() kind:word() options:(gap() o:option() { o })*
                { Statement::Node { alias, kind, options } }
        rule connect() -> Statement<'input>
            = "connect" boundary() gap() from:endpoint() gap() to:endpoint()
                { Statement::Connect { from, to } }
        rule gain() -> Statement<'input>
            = "gain" boundary() gap() alias:alias() gap() from:endpoint() gap() level:level()
                { Statement::Gain { alias, from, level } }
        rule mix() -> Statement<'input>
            = "mix" boundary() gap() alias:alias() gap() left:endpoint() gap() right:endpoint()
                { Statement::Mix { alias, left, right } }
        rule output() -> Statement<'input>
            = "output" boundary() gap() side:side() gap() from:endpoint()
                { Statement::Output { side, from } }
        rule statement() -> Statement<'input>
            = node() / connect() / gain() / mix() / output() / interface()
            / expected!("statement keyword")

        rule end() = quiet!{("#" [_]*)? ![_]} / expected!("end of statement")
        pub rule line() -> Option<Statement<'input>>
            = space()* s:statement()? space()* end() { s }
    }
}

pub(super) fn parse_line(text: &str, line: usize) -> Result<Option<Statement<'_>>, CompileError> {
    wgl::line(text).map_err(|error| {
        let token = text[error.location.offset..]
            .split(|c: char| c == '#' || c.is_whitespace())
            .next()
            .unwrap_or_default();
        let expected = |label| error.expected.tokens().any(|item| item == label);
        let message = if !token.is_empty() && expected("object alias") {
            format!("invalid object alias '{token}'")
        } else if !token.is_empty() && expected("statement keyword") {
            format!("invalid '{token}' statement")
        } else if expected("key=value") {
            format!("expected key=value, found '{token}'")
        } else if token.is_empty() {
            format!("expected {}", error.expected)
        } else {
            format!("expected {}, found '{token}'", error.expected)
        };
        CompileError::new(line, format!("column {}: {message}", error.location.column))
    })
}
