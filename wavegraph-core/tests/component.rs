//! Typed component lookup and fixed-capacity storage through the public API.
use wavegraph_core::component::{ComponentStore, ComponentStoreMut, ComponentTable};

#[derive(Debug, Eq, PartialEq)]
struct Cues<'a>(&'a [u32]);

#[test]
fn replacing_and_removing_components_works_at_capacity() {
    let frames = [12, 40, 120, 240];
    let mut table = ComponentTable::<u8, _, 2>::new();
    assert_eq!(table.insert(8, Cues(&frames[..1])), Ok(None));
    assert_eq!(table.insert(3, Cues(&frames[1..2])), Ok(None));
    assert_eq!(
        table.insert(3, Cues(&frames[2..3])),
        Ok(Some(Cues(&frames[1..2])))
    );

    let rejected = table.insert(5, Cues(&frames[3..])).expect_err("full");
    assert_eq!(rejected, Cues(&frames[3..]));
    let lookup: &dyn ComponentStore<u8, Cues<'_>> = &table;
    assert_eq!(lookup.get(5), None);
    assert_eq!(lookup.get(3), Some(&Cues(&frames[2..3])));
    assert_eq!(lookup.get(8), Some(&Cues(&frames[..1])));

    assert_eq!(table.remove(8), Some(Cues(&frames[..1])));
    assert_eq!(table.remove(8), None);
    assert_eq!(table.insert(5, rejected), Ok(None));
    let edit: &mut dyn ComponentStoreMut<u8, Cues<'_>> = &mut table;
    edit.get_mut(5).expect("reused slot").0 = &frames[1..];
    assert_eq!(edit.get_mut(8), None);

    let mut remaining = table
        .iter()
        .map(|(id, cues)| (id, cues.0))
        .collect::<Vec<_>>();
    remaining.sort_unstable_by_key(|&(id, _)| id);
    assert_eq!(remaining, [(3, &frames[2..3]), (5, &frames[1..])]);
}

#[test]
fn zero_capacity_is_an_empty_store() {
    let mut table = ComponentTable::<u8, u16, 0>::new();
    assert_eq!(table.insert(1, 120), Err(120));
    assert_eq!(table.get(1), None);
    assert_eq!(table.get_mut(1), None);
    assert_eq!(table.remove(1), None);
    assert_eq!(table.iter().next(), None);
}
