//! The evidence: the handlers installed around the running code, newest
//! first (Proposal 0162 Phase 3), the VM mirror of the C runtime's evidence
//! list in `runtime/c/effects.c`.
//!
//! The evidence lets `perform` find its handler without walking a separate
//! handler stack. Each entry bundles an effect tag, a fresh marker, the
//! operation clauses, and the evidence it was installed over, which is the
//! rest of the list. Lookup walks from the newest entry, so the most recently
//! installed handler wins, as the C runtime's `evv_lookup` does.
//!
//! @KI-246: an install adds one entry and shares the rest. The evidence was a
//! vector, and each install copied every entry outside it, so nested installs
//! took time and memory in the square of their depth. Entries are never
//! changed once built, so lists share their tails.

use std::rc::Rc;

use crate::runtime::handler_arm::HandlerArm;
use crate::syntax::Identifier;

/// One evidence entry, the VM mirror of the C runtime's.
///
/// The C entry stores tagged `i64`s; here the fields are VM-native values,
/// since the VM doesn't NaN-box.
#[derive(Debug, Clone, PartialEq)]
pub struct Evidence {
    /// Effect identifier (mirrors C `htag`).
    pub effect: Identifier,
    /// Fresh monotonically-increasing id uniquely identifying this handler
    /// instance. Mirrors C `marker` (C stores as tagged int).
    pub marker: u32,
    /// Operation clauses for this handler. Mirrors C `handler` (C stores a
    /// single clause closure; the VM keeps the per-op arm list because the VM
    /// dispatches by op name).
    pub arms: Rc<Vec<HandlerArm>>,
    /// The evidence this entry was installed over: the rest of the list.
    /// Mirrors C `parent_evv`.
    pub parent: EvidenceVector,
}

/// The evidence a piece of code runs under: its newest entry, or none.
/// Cloning it is a single `Rc` bump.
#[derive(Debug, Clone, Default)]
pub struct EvidenceVector {
    newest: Option<Rc<Evidence>>,
}

impl EvidenceVector {
    pub fn new() -> Self {
        Self::default()
    }

    /// How many handlers are installed: a walk of the list.
    pub fn len(&self) -> usize {
        self.iter().count()
    }

    pub fn is_empty(&self) -> bool {
        self.newest.is_none()
    }

    /// This evidence with an entry added in front. Mirrors C
    /// `flux_evv_insert`: one allocation, whatever is installed outside it.
    pub fn insert(
        &self,
        effect: Identifier,
        marker: u32,
        arms: Rc<Vec<HandlerArm>>,
    ) -> EvidenceVector {
        let entry = Evidence { effect, marker, arms, parent: self.clone() };
        EvidenceVector { newest: Some(Rc::new(entry)) }
    }

    /// The most recently installed entry for `effect`. Mirrors C
    /// `evv_lookup`.
    pub fn lookup(&self, effect: Identifier) -> Option<&Evidence> {
        self.iter().find(|entry| entry.effect == effect)
    }

    /// Whether both are the one evidence, not just equal ones: installing
    /// builds a fresh entry, so the same one means the same installation.
    pub fn is_same(&self, other: &EvidenceVector) -> bool {
        match (&self.newest, &other.newest) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }

    /// The entries, newest first.
    pub fn iter(&self) -> impl Iterator<Item = &Evidence> {
        std::iter::successors(self.newest.as_deref(), |entry| entry.parent.newest.as_deref())
    }
}

/// Entry by entry, in a loop rather than through each entry's parent, so
/// comparing long lists takes no stack per entry.
impl PartialEq for EvidenceVector {
    fn eq(&self, other: &Self) -> bool {
        let (mut ours, mut theirs) = (self.iter(), other.iter());
        loop {
            match (ours.next(), theirs.next()) {
                (None, None) => return true,
                (Some(a), Some(b))
                    if a.effect == b.effect && a.marker == b.marker && a.arms == b.arms => {}
                _ => return false,
            }
        }
    }
}

/// Frees the entries no other evidence shares in a loop, so a long list
/// freed at once takes no stack per entry.
impl Drop for EvidenceVector {
    fn drop(&mut self) {
        let mut next = self.newest.take();
        while let Some(entry) = next {
            match Rc::try_unwrap(entry) {
                Ok(mut entry) => next = entry.parent.newest.take(),
                Err(_) => break,
            }
        }
    }
}

/// Allocate a fresh marker. Mirrors C `flux_fresh_marker`. Single-threaded;
/// matches the rest of the VM's state model.
pub fn fresh_marker(counter: &mut u32) -> u32 {
    *counter = counter.wrapping_add(1);
    *counter
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::interner::Interner;

    fn effect_id(interner: &mut Interner, name: &str) -> Identifier {
        interner.intern(name)
    }

    #[test]
    fn insert_appends_and_lookup_finds_most_recent() {
        let mut interner = Interner::new();
        let console = effect_id(&mut interner, "Console");
        let clock = effect_id(&mut interner, "Clock");

        let arms = Rc::new(Vec::new());
        let evv = EvidenceVector::new();
        assert!(evv.is_empty());

        let evv = evv.insert(console, 1, arms.clone());
        let evv = evv.insert(clock, 2, arms.clone());
        let evv = evv.insert(console, 3, arms.clone());

        assert_eq!(evv.len(), 3);
        assert_eq!(evv.lookup(console).expect("console installed").marker, 3, "most recent wins");
        assert_eq!(evv.lookup(clock).expect("clock installed").marker, 2);
    }

    /// An install reaches the handlers outside it through its parent, not a
    /// copy of them, so the outermost handler's arms are held once however
    /// many installs sit above it.
    #[test]
    fn an_install_shares_the_handlers_outside_it_ki246() {
        let mut interner = Interner::new();
        let effect = effect_id(&mut interner, "E");
        let outer_arms = Rc::new(Vec::new());
        let inner_arms = Rc::new(Vec::new());
        let mut installed = vec![EvidenceVector::new().insert(effect, 1, outer_arms.clone())];
        for marker in 2..=101 {
            let above = installed.last().unwrap().insert(effect, marker, inner_arms.clone());
            installed.push(above);
        }
        assert_eq!(Rc::strong_count(&outer_arms), 2, "the test's own and the one install's");
    }

    /// A long list freed at once goes in a loop: freed through each entry's
    /// parent, it would take a stack frame per entry and overflow.
    #[test]
    fn a_long_list_frees_in_a_loop_ki246() {
        let mut interner = Interner::new();
        let effect = effect_id(&mut interner, "E");
        let arms = Rc::new(Vec::new());
        let mut evv = EvidenceVector::new();
        for marker in 0..1_000_000 {
            evv = evv.insert(effect, marker, arms.clone());
        }
        assert_eq!(evv, evv.clone(), "compared in a loop too");
        drop(evv);
        assert_eq!(Rc::strong_count(&arms), 1);
    }

    #[test]
    fn fresh_marker_monotonic() {
        let mut counter = 0u32;
        assert_eq!(fresh_marker(&mut counter), 1);
        assert_eq!(fresh_marker(&mut counter), 2);
        assert_eq!(fresh_marker(&mut counter), 3);
    }
}
