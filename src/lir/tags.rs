//! The numbers a native program knows constructors and effects by.
//!
//! @KI-145: a module's object is cached and linked into other programs, so a
//! tag may depend only on a name. Numbering a program's constructors one after
//! the other gave the same constructor another number in the next program.

use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
};

pub const SOME_TAG: i32 = 1;
pub const LEFT_TAG: i32 = 2;
pub const RIGHT_TAG: i32 = 3;
pub const CONS_TAG: i32 = 4;

/// The tag of the declared constructor `name`: a hash of the name, 31 bits so
/// that it stays positive, and never a built-in constructor's tag.
pub fn constructor_tag(name: &str) -> i32 {
    let hash = name_hash(name);
    let tag = ((hash ^ (hash >> 32)) & 0x7fff_ffff) as i32;
    if tag <= CONS_TAG { tag + CONS_TAG + 1 } else { tag }
}

/// Records for each of `names`, the constructors of one type, whether the low
/// byte of its tag tells it from the others. A name that several types declare
/// keeps `true` only if it holds in all of them.
///
/// A match may then compare that byte alone, which fits in a compare
/// instruction where the whole tag must be loaded into a register first.
pub fn record_byte_tags<K: Copy + Eq + Hash>(table: &mut HashMap<K, bool>, names: &[(K, &str)]) {
    let bytes: HashSet<u8> = names.iter().map(|(_, name)| constructor_tag(name) as u8).collect();
    let differ = bytes.len() == names.len();
    for (key, _) in names {
        table.entry(*key).and_modify(|known| *known &= differ).or_insert(differ);
    }
}

/// The tag of an effect or of one of its operations: a hash of its name, as
/// wide as an Int stored without a box. At 61 bits two names of one program
/// don't meet in practice, so nothing checks for it.
// @KI-359: this was the name's number in the interner, which differs between
// programs.
pub fn effect_tag(name: &str) -> i64 {
    (name_hash(name) >> 3) as i64
}

/// FNV-1a. Its result is in cached objects, so it can't be a hash that is
/// seeded or that a toolchain may change.
fn name_hash(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Two different names among `names` that share a tag. Their values could not
/// be told apart, so such a program can't be built.
pub fn tag_clash<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<(&'a str, &'a str)> {
    let mut seen: HashMap<i32, &str> = HashMap::new();
    names.into_iter().find_map(|name| {
        let first = *seen.entry(constructor_tag(name)).or_insert(name);
        (first != name).then_some((first, name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declared_constructor_never_gets_a_built_in_tag_ki145() {
        assert_ne!(constructor_tag("Ok"), constructor_tag("Err"));
        for name in ["", "A", "Ok", "Err", "JsonObject", "Ünï"] {
            assert!(constructor_tag(name) > CONS_TAG, "{name}");
        }
    }

    #[test]
    fn a_type_whose_low_bytes_meet_has_no_byte_tags_ki145() {
        assert_eq!(constructor_tag("Lemon") as u8, constructor_tag("Sloe") as u8);
        let mut table = HashMap::new();
        record_byte_tags(&mut table, &[(1, "Lemon"), (2, "Ab")]);
        assert_eq!(table, HashMap::from([(1, true), (2, true)]));
        record_byte_tags(&mut table, &[(1, "Lemon"), (3, "Sloe")]);
        assert_eq!(table, HashMap::from([(1, false), (2, true), (3, false)]));
        record_byte_tags(&mut table, &[(1, "Lemon"), (2, "Ab")]);
        assert!(!table[&1], "another type still declares it");
    }

    #[test]
    fn two_names_with_one_tag_are_found_ki145() {
        assert_eq!(tag_clash(["Ok", "Err", "Ok"]), None);
        let names: Vec<String> = (0..200_000).map(|n| format!("C{n}")).collect();
        let (first, second) =
            tag_clash(names.iter().map(String::as_str)).expect("a clash in 200,000 names");
        assert_ne!(first, second);
        assert_eq!(constructor_tag(first), constructor_tag(second));
    }
}
