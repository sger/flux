//! Constructor names, compared by address.

use std::{
    collections::HashMap,
    fmt,
    sync::{LazyLock, Mutex},
};

/// The aligned box a name lives in, so that a [`CtorId`]'s address has the
/// three low zero bits a stack slot's payload leaves out.
#[repr(align(8))]
struct CtorName(Box<str>);

/// The name of a constructor, interned for the whole process.
///
/// Every name is stored once and never freed, so two ids are equal exactly
/// when their names are, on any thread. Two constructors of different types
/// that share a name share the id: the VM has always told them apart by name
/// alone. An address means nothing in another process, so a cache or a trace
/// writes [`name`](CtorId::name).
///
/// @KI-277: a constructor test compares two addresses. It used to copy the
/// name into a new string and compare the text.
#[derive(Clone, Copy)]
pub struct CtorId(&'static CtorName);

static NAMES: LazyLock<Mutex<HashMap<&'static str, CtorId>>> = LazyLock::new(Default::default);

impl CtorId {
    pub fn new(name: &str) -> Self {
        // A panic can't leave the table half changed, so a poisoned lock is
        // still good.
        let mut names = NAMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(id) = names.get(name) {
            return *id;
        }
        let id = CtorId(Box::leak(Box::new(CtorName(name.into()))));
        names.insert(id.name(), id);
        id
    }

    #[inline]
    pub fn name(self) -> &'static str {
        &self.0.0
    }

    /// The address that stands for this id in a stack slot.
    #[inline]
    pub(crate) fn address(self) -> u64 {
        std::ptr::from_ref(self.0).expose_provenance() as u64
    }

    /// The id at `address`.
    ///
    /// # Safety
    /// `address` must come from [`address`](CtorId::address) in this process.
    #[inline]
    pub(crate) unsafe fn from_address(address: u64) -> Self {
        // SAFETY: the caller's address is that of a name, and no name is freed.
        CtorId(unsafe { &*std::ptr::with_exposed_provenance::<CtorName>(address as usize) })
    }
}

impl PartialEq for CtorId {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}

impl Eq for CtorId {}

impl fmt::Display for CtorId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl fmt::Debug for CtorId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.name(), f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_has_one_id_on_every_thread() {
        let here = CtorId::new("Leaf");
        let there = std::thread::spawn(|| CtorId::new("Leaf")).join().unwrap();
        assert_eq!(here, there);
        assert_ne!(here, CtorId::new("Node"));
        assert_eq!(here.name(), "Leaf");
    }

    #[test]
    fn an_address_gives_back_its_id() {
        let id = CtorId::new("Node");
        assert_eq!(id.address() & 0x7, 0);
        assert_eq!(unsafe { CtorId::from_address(id.address()) }, id);
    }
}
