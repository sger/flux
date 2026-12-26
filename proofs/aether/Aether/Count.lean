import Aether.Run

/-!
# Counting references

`Counted h held` says that every location something refers to is a live cell,
and that its count covers those references. A count may be too high, which is a
leak and not a fault. `held` counts the references from outside the heap, and
`heapRefs` those from the fields of cells. A shell's fields don't count: they
went to the names of an arm.

The main result is `release_ok`: releasing references that are counted never
faults, and it leaves what is still referred to as it was.
-/

namespace Aether

def cellRefs : Option Cell → Loc → Nat
  | some c, l => if c.shell then 0 else c.fields.count l
  | none, _ => 0

def heapRefs : Heap → Loc → Nat
  | [], _ => 0
  | c :: h, l => cellRefs c l + heapRefs h l

structure Counted (h : Heap) (held : Loc → Nat) : Prop where
  covered : ∀ l, 0 < held l + heapRefs h l → ∃ c, h[l]? = some (some c) ∧ c.shell = false ∧
    (c.plain = true ∨ held l + heapRefs h l ≤ c.count)
  /-- A value that needs no count holds nothing. -/
  plain : ∀ (l : Loc) (c : Cell), h[l]? = some (some c) → c.plain = true →
    c.fields = [] ∧ c.shell = false

/-- `new` is what is left of `old`: some cells are gone, and some counts are
different. -/
structure Rest (old new : Heap) : Prop where
  length : new.length = old.length
  same : ∀ (l : Loc) (c : Cell), new[l]? = some (some c) → ∃ d, old[l]? = some (some d) ∧
    c.tag = d.tag ∧ c.fields = d.fields ∧ c.shell = d.shell ∧ c.plain = d.plain
  shells : ∀ (l : Loc) (c : Cell), old[l]? = some (some c) → c.shell = true ∨ c.plain = true →
    new[l]? = some (some c)

theorem Rest.refl (h : Heap) : Rest h h :=
  ⟨rfl, fun _ c hc => ⟨c, hc, rfl, rfl, rfl, rfl⟩, fun _ _ hc _ => hc⟩

theorem Rest.trans {a b c : Heap} (ab : Rest a b) (bc : Rest b c) : Rest a c where
  length := bc.length.trans ab.length
  same l x hx := by
    obtain ⟨y, hy, h1, h2, h3, h4⟩ := bc.same l x hx
    obtain ⟨z, hz, g1, g2, g3, g4⟩ := ab.same l y hy
    exact ⟨z, hz, h1.trans g1, h2.trans g2, h3.trans g3, h4.trans g4⟩
  shells l x hx hs := bc.shells l x (ab.shells l x hx hs) hs

/-! ## Sums over the heap -/

theorem heapRefs_set (h : Heap) (l : Loc) (new old : Option Cell) (m : Loc)
    (hl : h[l]? = some old) :
    heapRefs (h.set l new) m + cellRefs old m = heapRefs h m + cellRefs new m := by
  induction h generalizing l with
  | nil => simp at hl
  | cons c h ih =>
    cases l with
    | zero => simp at hl; subst hl; simp [heapRefs]; omega
    | succ l => simp at hl; have := ih l hl; simp [heapRefs]; omega

theorem heapRefs_append (h : Heap) (c : Option Cell) (m : Loc) :
    heapRefs (h ++ [c]) m = heapRefs h m + cellRefs c m := by
  induction h with
  | nil => simp [heapRefs]
  | cons d h ih => simp [heapRefs, ih]; omega

theorem cellRefs_le (h : Heap) (l : Loc) (c : Option Cell) (m : Loc) (hl : h[l]? = some c) :
    cellRefs c m ≤ heapRefs h m := by
  have := heapRefs_set h l none c m hl
  simp [cellRefs] at this; simp [cellRefs]; omega

def fieldsOf (c : Option Cell) : Nat := (c.map (·.fields.length)).getD 0

theorem fieldCount_eq (h : Heap) : h.fieldCount = (h.map fieldsOf).sum := by
  have (n : Nat) (h : Heap) : h.foldl (fun n c => n + fieldsOf c) n = n + (h.map fieldsOf).sum := by
    induction h generalizing n with
    | nil => simp
    | cons c h ih => simp [ih]; omega
  have := this 0 h
  simpa [Heap.fieldCount, fieldsOf] using this

theorem fieldCount_set (h : Heap) (l : Loc) (new old : Option Cell) (hl : h[l]? = some old) :
    Heap.fieldCount (h.set l new) + fieldsOf old = h.fieldCount + fieldsOf new := by
  simp only [fieldCount_eq]
  induction h generalizing l with
  | nil => simp at hl
  | cons c h ih =>
    cases l with
    | zero => simp at hl; subst hl; simp; omega
    | succ l => simp at hl; have := ih l hl; simp at this ⊢; omega

theorem lt_of_getElem? {α : Type} {xs : List α} {i : Nat} {x : α} (h : xs[i]? = some x) :
    i < xs.length := by
  rcases Nat.lt_or_ge i xs.length with h' | h'
  · exact h'
  · rw [List.getElem?_eq_none h'] at h; cases h

/-! ## Changing one cell -/

theorem Counted.mono {h : Heap} {held held' : Loc → Nat} (hc : Counted h held)
    (le : ∀ l, held' l ≤ held l) : Counted h held' where
  covered l hl := by
    have := le l
    obtain ⟨c, h1, h2, h3⟩ := hc.covered l (by omega)
    exact ⟨c, h1, h2, h3.imp id (by omega)⟩
  plain := hc.plain

/-- Frees the last reference to a cell. What it held is handed over. -/
theorem Counted.free {h : Heap} {held : Loc → Nat} {l : Loc} {c : Cell}
    (hc : Counted h fun m => held m + [l].count m) (hl : h[l]? = some (some c))
    (hp : c.plain = false) (hn : c.count ≤ 1) :
    Counted (h.set l none) (fun m => held m + c.fields.count m) ∧ Rest h (h.set l none) := by
  obtain ⟨d, h1, h2, h3⟩ := hc.covered l (by simp; omega)
  rw [hl] at h1; cases h1
  simp [hp] at h3
  have refs (m : Loc) : heapRefs (h.set l none) m + c.fields.count m = heapRefs h m := by
    have := heapRefs_set h l none (some c) m hl
    simpa [cellRefs, h2] using this
  refine ⟨⟨fun m hm => ?_, fun m d hd hpd => ?_⟩, ?_, fun m d hd => ?_, fun m d hd hs => ?_⟩
  · have := refs m
    by_cases hml : m = l
    · subst hml; omega
    · obtain ⟨d, g1, g2, g3⟩ := hc.covered m (by omega)
      have : [l].count m = 0 := by simp [List.count_eq_zero]; exact hml
      exact ⟨d, by rw [List.getElem?_set_ne (Ne.symm hml)]; exact g1, g2, g3.imp id (by omega)⟩
  · by_cases hml : m = l
    · subst hml; simp [List.getElem?_set] at hd
    · rw [List.getElem?_set_ne (Ne.symm hml)] at hd; exact hc.plain m d hd hpd
  · simp
  · by_cases hml : m = l
    · subst hml; simp [List.getElem?_set] at hd
    · rw [List.getElem?_set_ne (Ne.symm hml)] at hd; exact ⟨d, hd, rfl, rfl, rfl, rfl⟩
  · by_cases hml : m = l
    · subst hml; rw [hl] at hd; cases hd; simp [h2, hp] at hs
    · rw [List.getElem?_set_ne (Ne.symm hml)]; exact hd

/-- Changes a count, in step with the references to that cell. -/
theorem Counted.recount {h : Heap} {held held' : Loc → Nat} {l : Loc} {c : Cell} {n : Nat}
    (hc : Counted h held) (hl : h[l]? = some (some c)) (hs : c.shell = false)
    (hp : c.plain = true ∨ held' l + heapRefs h l ≤ n)
    (he : ∀ m, m ≠ l → held' m = held m) :
    Counted (h.set l (some { c with count := n })) held' := by
  have refs (m : Loc) : heapRefs (h.set l (some { c with count := n })) m = heapRefs h m := by
    have := heapRefs_set h l (some { c with count := n }) (some c) m hl
    simp [cellRefs] at this; omega
  have hlt := lt_of_getElem? hl
  refine ⟨fun m hm => ?_, fun m d hd hpd => ?_⟩
  · rw [refs] at hm ⊢
    by_cases hml : m = l
    · subst hml
      exact ⟨{ c with count := n }, by simp [hlt], hs, hp⟩
    · rw [List.getElem?_set_ne (Ne.symm hml), he m hml] at *
      exact hc.covered m hm
  · by_cases hml : m = l
    · subst hml; simp [hlt] at hd; subst hd
      exact hc.plain m c hl hpd
    · rw [List.getElem?_set_ne (Ne.symm hml)] at hd; exact hc.plain m d hd hpd

theorem same_recount {h : Heap} {l : Loc} {c : Cell} {n : Nat} (hl : h[l]? = some (some c)) :
    ∀ (m : Loc) (x : Cell), (h.set l (some { c with count := n }))[m]? = some (some x) →
      ∃ d, h[m]? = some (some d) ∧
        x.tag = d.tag ∧ x.fields = d.fields ∧ x.shell = d.shell ∧ x.plain = d.plain := by
  intro m x hx
  by_cases hml : m = l
  · subst hml
    simp [lt_of_getElem? hl] at hx; subst hx
    exact ⟨c, hl, rfl, rfl, rfl, rfl⟩
  · rw [List.getElem?_set_ne (Ne.symm hml)] at hx; exact ⟨x, hx, rfl, rfl, rfl, rfl⟩

/-! ## Releasing -/

theorem releaseSteps_ok (n : Nat) (h : Heap) (ls : List Loc) (held : Loc → Nat)
    (hc : Counted h fun m => held m + ls.count m) (hn : ls.length + h.fieldCount ≤ n) :
    ∃ h', releaseSteps n h ls = .ok h' ∧ Counted h' held ∧ Rest h h' := by
  induction n generalizing h ls with
  | zero =>
    cases ls with
    | nil => exact ⟨h, by simp [releaseSteps], by simpa using hc, Rest.refl h⟩
    | cons l ls => simp at hn
  | succ n ih =>
    cases ls with
    | nil => exact ⟨h, by simp [releaseSteps], by simpa using hc, Rest.refl h⟩
    | cons l ls =>
      have split (m : Loc) : (l :: ls).count m = ls.count m + [l].count m := by
        rw [← List.singleton_append, List.count_append]; omega
      simp only [split] at hc
      obtain ⟨c, h1, h2, h3⟩ := hc.covered l (by simp; omega)
      simp only [releaseSteps, h1]
      rw [ite_eq_right (by simp [h2])]
      simp only [List.length_cons] at hn
      by_cases hp : c.plain = true
      · rw [ite_eq_left hp]
        exact ih h ls (hc.mono fun m => by omega) (by omega)
      · rw [ite_eq_right hp]
        have hp' : c.plain = false := by simpa using hp
        by_cases h1n : c.count ≤ 1
        · rw [ite_eq_left h1n]
          obtain ⟨hc', hr⟩ := Counted.free (held := fun m => held m + ls.count m) (l := l)
            (hc.mono fun m => by omega) h1 hp' h1n
          have hf := fieldCount_set h l none (some c) h1
          simp [fieldsOf] at hf
          obtain ⟨h', g1, g2, g3⟩ := ih (h.set l none) (c.fields ++ ls)
            (hc'.mono fun m => by simp [List.count_append]; omega) (by simp; omega)
          exact ⟨h', g1, g2, hr.trans g3⟩
        · rw [ite_eq_right h1n]
          simp [hp'] at h3
          have hc' := hc.recount (held' := fun m => held m + ls.count m) (n := c.count - 1)
            h1 h2 (Or.inr (by omega))
            (fun m hml => by
              have : [l].count m = 0 := by simp [List.count_eq_zero]; exact hml
              omega)
          have hf := fieldCount_set h l (some { c with count := c.count - 1 }) (some c) h1
          simp [fieldsOf] at hf
          obtain ⟨h', g1, g2, g3⟩ := ih _ ls hc' (by omega)
          refine ⟨h', g1, g2, Rest.trans ⟨by simp, same_recount h1, fun m d hd hs => ?_⟩ g3⟩
          by_cases hml : m = l
          · subst hml; rw [h1] at hd; cases hd; simp [h2, hp'] at hs
          · rw [List.getElem?_set_ne (Ne.symm hml)]; exact hd

/-- Giving up references that are counted doesn't fault. -/
theorem release_ok (h : Heap) (ls : List Loc) (held : Loc → Nat)
    (hc : Counted h fun m => held m + ls.count m) :
    ∃ h', release h ls = .ok h' ∧ Counted h' held ∧ Rest h h' :=
  releaseSteps_ok _ h ls held hc (Nat.le_refl _)

/-- Giving up the last reference to a cell frees it. -/
theorem release_last (h : Heap) (l : Loc) (c : Cell) (held : Loc → Nat)
    (hc : Counted h fun m => held m + [l].count m) (hl : h[l]? = some (some c))
    (hp : c.plain = false) (hn : c.count ≤ 1) :
    ∃ h', release h [l] = .ok h' ∧ Counted h' held ∧ Rest h h' ∧ h'[l]? = some none := by
  obtain ⟨d, h1, h2, -⟩ := hc.covered l (by simp; omega)
  rw [hl] at h1; cases h1
  obtain ⟨hc', hr⟩ := hc.free hl hp hn
  have hf := fieldCount_set h l none (some c) hl
  simp [fieldsOf] at hf
  obtain ⟨h', g1, g2, g3⟩ := releaseSteps_ok h.fieldCount _ c.fields held hc' (by omega)
  refine ⟨h', ?_, g2, hr.trans g3, ?_⟩
  · have : [l].length + h.fieldCount = h.fieldCount + 1 := by simp; omega
    simp only [release, this, releaseSteps, hl, List.append_nil]
    rw [ite_eq_right (by simp [h2]), ite_eq_right (by simp [hp]), ite_eq_left hn]
    exact g1
  · have hlt : l < h'.length := by rw [g3.length, List.length_set]; exact lt_of_getElem? hl
    rcases hx : h'[l]? with _ | _ | x
    · exact absurd (List.getElem?_eq_none_iff.mp hx) (Nat.not_le.mpr hlt)
    · rfl
    · obtain ⟨d, hd, _⟩ := g3.same l x hx
      simp [List.getElem?_set] at hd

end Aether
