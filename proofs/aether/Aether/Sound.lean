import Aether.Check
import Aether.Count

/-!
# An accepted plan never misuses memory

`Inv` relates what the checker knows at a point of a plan to the heap at that
point. Each step that the checker accepts keeps it, and under it no step faults.
`check_sound` follows by induction over the plan.
-/

namespace Aether

def PlainAt (h : Heap) (env : Env) (x : Var) : Prop :=
  ∃ l c, env x = some l ∧ h[l]? = some (some c) ∧ c.plain = true

/-- The names that may be read: `x` holds a reference, or needs no count, or is
a view into a name that may be read. -/
inductive Reach (s : State) (h : Heap) (env : Env) : Var → Prop
  | own {x : Var} : 0 < s.own x → Reach s h env x
  | plain {x : Var} : PlainAt h env x → Reach s h env x
  | view {x p : Var} : s.parent x = some p → Reach s h env p → Reach s h env x

/-- The references to `l` that names hold. -/
def ownRefs (own : Var → Nat) (env : Env) : List Var → Loc → Nat
  | [], _ => 0
  | x :: xs, l => (if env x = some l then own x else 0) + ownRefs own env xs l

/-- `held` counts references that no name or cell holds: those on their way into
a new cell, or about to be released. -/
structure Inv (s : State) (h : Heap) (env : Env) (held : Loc → Nat) : Prop where
  nodup : s.bound.Nodup
  fresh : ∀ x, x ∉ s.bound → s.own x = 0 ∧ s.plain x = false ∧ s.parent x = none ∧
    s.arm x = none ∧ s.shell x = false ∧ env x = none
  located : ∀ x, x ∈ s.bound → ∃ l, env x = some l ∧ l < h.length
  parents : ∀ x p, s.parent x = some p → p ∈ s.bound
  arms : ∀ x t ys, s.arm x = some (t, ys) → ys.Nodup ∧ x ∉ ys ∧ ∀ y, y ∈ ys → y ∈ s.bound
  /-- Only a missing rule sets these. -/
  strict : ∀ x, s.gone x = false ∧ s.loose x = false
  plainCell : ∀ x, s.plain x = true → PlainAt h env x
  counted : Counted h fun l => ownRefs s.own env s.bound l + held l
  /-- A view is its parent's value, or a field of it. -/
  view : ∀ x p l m c, s.parent x = some p → Reach s h env p → env x = some l → env p = some m →
    h[m]? = some (some c) → l = m ∨ l ∈ c.fields
  /-- A matched value still has the shape its arm recorded. -/
  arm : ∀ x t ys l c, s.arm x = some (t, ys) → Reach s h env x ∨ s.shell x = true →
    env x = some l → h[l]? = some (some c) → c.tag = t ∧ ys.map env = c.fields.map some
  armParent : ∀ x t ys y, s.arm x = some (t, ys) → Reach s h env x → y ∈ ys →
    s.parent y = some x ∨ PlainAt h env y
  shell : ∀ x, s.shell x = true →
    ∃ l c, env x = some l ∧ h[l]? = some (some c) ∧ (c.plain = true ∨ c.shell = true)
  /-- Two names never share a shell. -/
  shellOne : ∀ x y l c, s.shell x = true → s.shell y = true → env x = some l →
    env y = some l → h[l]? = some (some c) → c.shell = true → x = y

/-! ## References held by names -/

theorem update_self {α : Type} (f : Var → α) (x : Var) (a : α) : update f x a x = a := by
  simp [update]

theorem update_ne {α : Type} (f : Var → α) {x y : Var} (a : α) (h : y ≠ x) :
    update f x a y = f y := by simp [update, h]

theorem ownRefs_congr {own own' : Var → Nat} {env env' : Env} {xs : List Var}
    (h : ∀ x, x ∈ xs → own x = own' x ∧ env x = env' x) (l : Loc) :
    ownRefs own env xs l = ownRefs own' env' xs l := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    have hx := h x (by simp)
    simp only [ownRefs, hx.1, hx.2, ih fun y hy => h y (by simp [hy])]

theorem ownRefs_update {own : Var → Nat} {env : Env} {xs : List Var} {x : Var} (v : Nat)
    (nd : xs.Nodup) (hx : x ∈ xs) (l : Loc) :
    ownRefs (update own x v) env xs l + (if env x = some l then own x else 0) =
      ownRefs own env xs l + (if env x = some l then v else 0) := by
  induction xs with
  | nil => cases hx
  | cons y xs ih =>
    rw [List.nodup_cons] at nd
    by_cases hxy : x = y
    · subst hxy
      have : ownRefs (update own x v) env xs l = ownRefs own env xs l :=
        ownRefs_congr (fun z hz => ⟨update_ne _ _ (by rintro rfl; exact nd.1 hz), rfl⟩) l
      simp only [ownRefs, update_self, this]; omega
    · have hx' : x ∈ xs := by simpa [hxy] using hx
      have := ih nd.2 hx'
      simp only [ownRefs, update_ne own v (Ne.symm hxy)]; omega

theorem own_le_ownRefs {own : Var → Nat} {env : Env} {xs : List Var} {x : Var} {l : Loc}
    (hx : x ∈ xs) (hl : env x = some l) : own x ≤ ownRefs own env xs l := by
  induction xs with
  | nil => cases hx
  | cons y xs ih =>
    rcases List.mem_cons.mp hx with rfl | hx
    · simp [ownRefs, hl]
    · have := ih hx; simp only [ownRefs]; omega

/-- Each name of `ys` gains a reference to its value. -/
theorem ownRefs_heirs {own : Var → Nat} {env : Env} {xs ys : List Var} (nd : xs.Nodup)
    (ndy : ys.Nodup) (hy : ∀ y, y ∈ ys → y ∈ xs) (l : Loc) :
    ownRefs (fun y => if y ∈ ys then own y + 1 else own y) env xs l =
      ownRefs own env xs l + (ys.map env).count (some l) := by
  induction ys with
  | nil => simp
  | cons a ys ih =>
    rw [List.nodup_cons] at ndy
    have ih := ih ndy.2 fun y h => hy y (by simp [h])
    have hf : (fun y => if y ∈ a :: ys then own y + 1 else own y) =
        update (fun y => if y ∈ ys then own y + 1 else own y) a (own a + 1) := by
      funext y
      by_cases h : y = a
      · subst h; simp [update]
      · simp [update, h]
    have hu := ownRefs_update (own := fun y => if y ∈ ys then own y + 1 else own y) (env := env)
      (own a + 1) nd (hy a (by simp)) l
    simp only [ndy.1, ite_false] at hu
    rw [hf, List.map_cons, List.count_cons]
    by_cases h : env a = some l <;> simp [h] at hu ⊢ <;> omega

theorem count_cons_split (a : Loc) (ls : List Loc) (l : Loc) :
    (a :: ls).count l = [a].count l + ls.count l := by
  rw [← List.singleton_append, List.count_append]

theorem count_map_some (ls : List Loc) (l : Loc) : (ls.map some).count (some l) = ls.count l := by
  induction ls with
  | nil => rfl
  | cons a ls ih => simp [List.count_cons, ih]

/-! ## Names that may be read -/

theorem Reach.back {s s' : State} {h h' : Heap} {env : Env}
    (own : ∀ x, 0 < s'.own x → Reach s h env x)
    (parent : ∀ x p, s'.parent x = some p → s.parent x = some p)
    (same : ∀ (l : Loc) (c : Cell), h'[l]? = some (some c) → c.plain = true →
      ∃ d, h[l]? = some (some d) ∧ d.plain = true)
    {x : Var} (r : Reach s' h' env x) : Reach s h env x := by
  induction r with
  | own hx => exact own _ hx
  | plain hx =>
    obtain ⟨l, c, h1, h2, h3⟩ := hx
    obtain ⟨d, h4, h5⟩ := same l c h2 h3
    exact .plain ⟨l, d, h1, h4, h5⟩
  | view hp _ ih => exact .view (parent _ _ hp) ih

namespace Inv

variable {s s' : State} {h h' : Heap} {env : Env} {held held' : Loc → Nat} {x y : Var} {l : Loc}

theorem reach_bound (i : Inv s h env held) (r : Reach s h env x) : x ∈ s.bound := by
  apply Classical.byContradiction; intro hx
  obtain ⟨h1, -, h3, -, -, h6⟩ := i.fresh x hx
  cases r with
  | own h => omega
  | plain h => obtain ⟨l, c, h, -⟩ := h; rw [h6] at h; cases h
  | view h _ => rw [h3] at h; cases h

/-- What may be read is a live cell with its fields in place. -/
theorem live (i : Inv s h env held) (r : Reach s h env x) :
    ∃ l c, env x = some l ∧ h[l]? = some (some c) ∧ c.shell = false := by
  induction r with
  | @own x hx =>
    obtain ⟨l, hl, -⟩ := i.located x (i.reach_bound (.own hx))
    have := own_le_ownRefs (own := s.own) (i.reach_bound (.own hx)) hl
    obtain ⟨c, h1, h2, -⟩ := i.counted.covered l (by omega)
    exact ⟨l, c, hl, h1, h2⟩
  | plain hx =>
    obtain ⟨l, c, h1, h2, h3⟩ := hx
    exact ⟨l, c, h1, h2, (i.counted.plain l c h2 h3).2⟩
  | @view x p hp r ih =>
    obtain ⟨m, d, h1, h2, h3⟩ := ih
    obtain ⟨l, hl, -⟩ := i.located x (i.reach_bound (.view hp r))
    rcases i.view x p l m d hp r hl h1 h2 with rfl | hf
    · exact ⟨l, d, hl, h2, h3⟩
    · have := cellRefs_le h m (some d) l h2
      have hpos : 0 < d.fields.count l := List.count_pos_iff.mpr hf
      simp [cellRefs, h3] at this
      obtain ⟨c, g1, g2, -⟩ := i.counted.covered l (by omega)
      exact ⟨l, c, hl, g1, g2⟩

theorem field_lt (i : Inv s h env held) {c : Cell} {k : Loc} (hc : h[l]? = some (some c))
    (hs : c.shell = false) (hk : k ∈ c.fields) : k < h.length := by
  have hle := cellRefs_le h l (some c) k hc
  have hpos : 0 < c.fields.count k := List.count_pos_iff.mpr hk
  simp [cellRefs, hs] at hle
  obtain ⟨d, h1, -⟩ := i.counted.covered k (by omega)
  exact lt_of_getElem? h1

theorem readable_reach (i : Inv s h env held) {n : Nat} (r : s.readableIn n x = true) :
    Reach s h env x := by
  induction n generalizing x with
  | zero => simp [State.readableIn] at r; exact .own r
  | succ n ih =>
    simp only [State.readableIn, (i.strict x).1, (i.strict x).2] at r
    by_cases ho : 0 < s.own x
    · exact .own ho
    · simp [ho] at r
      split at r
      · rename_i p hp; exact .view hp (ih r)
      · cases r

end Inv

theorem read_ok {s : State} {x : Var} (h : s.read x = .ok ()) :
    x ∈ s.bound ∧ (s.plain x = true ∨ s.readable x = true) := by
  unfold State.read at h
  split at h
  · cases h
  · rename_i hb
    split at h
    · rename_i hr; exact ⟨by simpa using hb, by simpa using hr⟩
    · cases h

/-- Taking a reference from `x`: nothing if it needs no count, else its own. -/
def Taken (s s' : State) (x : Var) : Prop :=
  (s.plain x = true ∧ s' = s) ∨
    (0 < s.own x ∧ s' = { s with own := update s.own x (s.own x - 1) })

theorem give_ok {s s' : State} {x : Var} (h : s.give .sound x = .ok s') :
    x ∈ s.bound ∧ Taken s s' x := by
  unfold State.give at h
  cases hr : s.read x with
  | error e => simp [hr, bind, Except.bind] at h
  | ok u =>
    refine ⟨(read_ok hr).1, ?_⟩
    simp only [hr, bind, Except.bind] at h
    split at h
    · rename_i hp; cases h; exact .inl ⟨hp, rfl⟩
    · split at h
      · rename_i ho; cases h; exact .inr ⟨ho, rfl⟩
      · cases h

theorem release_taken {s s' : State} {x : Var} (h : s.release .sound x = .ok s') :
    x ∈ s.bound ∧ Taken s s' x := by
  unfold State.release at h
  split at h
  · cases h
  · rename_i hb
    refine ⟨by simpa using hb, ?_⟩
    split at h
    · rename_i hp; cases h; exact .inl ⟨hp, rfl⟩
    · split at h
      · rename_i ho; cases h; exact .inr ⟨ho, rfl⟩
      · split at h
        · cases h
        · cases h

theorem bind_ok {s s' : State} {x : Var} {n : Nat} {p : Option Var} (h : s.bind x n p = .ok s') :
    x ∉ s.bound ∧ s' = { s with
      bound := x :: s.bound, own := update s.own x n, parent := update s.parent x p } := by
  unfold State.bind at h
  split at h
  · cases h
  · rename_i hb; cases h; exact ⟨by simpa using hb, rfl⟩

namespace Inv

variable {s s' : State} {h h' : Heap} {env : Env} {held held' : Loc → Nat} {x y : Var} {l : Loc}

theorem read_reach (i : Inv s h env held) (r : s.read x = .ok ()) : Reach s h env x := by
  rcases (read_ok r).2 with hp | hr
  · exact .plain (i.plainCell x hp)
  · exact i.readable_reach hr

/-! ## Steps that bind no name -/

/-- The rule for a step that binds no name: what may still be read could be read
before, and is as it was. -/
theorem change (i : Inv s h env held) (bound : s'.bound = s.bound) (plain : s'.plain = s.plain)
    (arm : s'.arm = s.arm) (gone : s'.gone = s.gone) (loose : s'.loose = s.loose)
    (own : ∀ x, 0 < s'.own x → Reach s h env x)
    (parent : ∀ x p, s'.parent x = some p → s.parent x = some p)
    (length : h'.length = h.length)
    (same : ∀ (l : Loc) (c : Cell), h'[l]? = some (some c) → ∃ d, h[l]? = some (some d) ∧
      c.tag = d.tag ∧ c.fields = d.fields ∧ c.plain = d.plain)
    (keep : ∀ (l : Loc) (c : Cell), h[l]? = some (some c) → c.plain = true →
      ∃ d, h'[l]? = some (some d) ∧ d.plain = true)
    (counted : Counted h' fun l => ownRefs s'.own env s.bound l + held' l)
    (armParent : ∀ x t ys y, s.arm x = some (t, ys) → Reach s h env x → Reach s' h' env x →
      y ∈ ys → s.parent y = some x → s'.parent y = some x ∨ PlainAt h env y)
    (known : ∀ x, s'.shell x = true → Reach s h env x ∨ s.shell x = true)
    (shell : ∀ x, s'.shell x = true →
      ∃ l c, env x = some l ∧ h'[l]? = some (some c) ∧ (c.plain = true ∨ c.shell = true))
    (shellOne : ∀ x y l c, s'.shell x = true → s'.shell y = true → env x = some l →
      env y = some l → h'[l]? = some (some c) → c.shell = true → x = y) :
    Inv s' h' env held' := by
  have back {x : Var} (r : Reach s' h' env x) : Reach s h env x :=
    r.back own parent fun l c hc hp => by
      obtain ⟨d, h1, -, -, h4⟩ := same l c hc; exact ⟨d, h1, h4 ▸ hp⟩
  have still {x : Var} (p : PlainAt h env x) : PlainAt h' env x := by
    obtain ⟨l, c, h1, h2, h3⟩ := p
    obtain ⟨d, h4, h5⟩ := keep l c h2 h3
    exact ⟨l, d, h1, h4, h5⟩
  refine ⟨bound ▸ i.nodup, ?_, ?_, ?_, ?_, ?_, ?_, bound ▸ counted, ?_, ?_, ?_, shell, shellOne⟩
  · intro x hx
    rw [bound] at hx
    obtain ⟨-, h2, h3, h4, h5, h6⟩ := i.fresh x hx
    have dead : ¬ Reach s h env x := fun r => hx (i.reach_bound r)
    refine ⟨?_, plain ▸ h2, ?_, arm ▸ h4, ?_, h6⟩
    · exact Nat.eq_zero_of_not_pos fun h => dead (own x h)
    · cases hp : s'.parent x with
      | none => rfl
      | some p => rw [parent x p hp] at h3; cases h3
    · cases hs : s'.shell x with
      | false => rfl
      | true => rcases known x hs with r | r; exact (dead r).elim; rw [h5] at r; cases r
  · intro x hx; rw [length]; exact i.located x (bound ▸ hx)
  · intro x p hp; rw [bound]; exact i.parents x p (parent x p hp)
  · intro x t ys ha; rw [bound]; exact i.arms x t ys (arm ▸ ha)
  · intro x; rw [gone, loose]; exact i.strict x
  · intro x hx; exact still (i.plainCell x (plain ▸ hx))
  · intro x p l m c hp r hl hm hc
    obtain ⟨d, h1, -, h3, -⟩ := same m c hc
    rw [h3]; exact i.view x p l m d (parent x p hp) (back r) hl hm h1
  · intro x t ys l c ha r hl hc
    obtain ⟨d, h1, h2, h3, -⟩ := same l c hc
    rw [h2, h3]; refine i.arm x t ys l d (arm ▸ ha) ?_ hl h1
    rcases r with r | r
    · exact .inl (back r)
    · exact known x r
  · intro x t ys y ha r hy
    rw [arm] at ha
    rcases i.armParent x t ys y ha (back r) hy with hp | hp
    · exact (armParent x t ys y ha (back r) r hy hp).imp id still
    · exact .inr (still hp)

/-- Only the references that no name holds change. -/
theorem heap (i : Inv s h env held) (r : Rest h h')
    (counted : Counted h' fun l => ownRefs s.own env s.bound l + held' l) :
    Inv s h' env held' :=
  i.change rfl rfl rfl rfl rfl (fun _ => .own) (fun _ _ h => h) r.length
    (fun l c hc => by obtain ⟨d, h1, h2, h3, -, h5⟩ := r.same l c hc; exact ⟨d, h1, h2, h3, h5⟩)
    (fun l c hc hp => ⟨c, r.shells l c hc (.inr hp), hp⟩) counted
    (fun _ _ _ _ _ _ _ _ hp => .inl hp) (fun _ => .inr)
    (fun x hx => by
      obtain ⟨l, c, h1, h2, h3⟩ := i.shell x hx
      exact ⟨l, c, h1, r.shells l c h2 h3.symm, h3⟩)
    (fun x y l c hx hy h1 h2 h3 h4 => by
      obtain ⟨d, g1, -, -, g4, -⟩ := r.same l c h3
      exact i.shellOne x y l d hx hy h1 h2 g1 (g4 ▸ h4))

theorem congr (i : Inv s h env held) (e : ∀ l, held l = held' l) : Inv s h env held' := by
  have : held = held' := funext e
  exact this ▸ i

/-- A name gives up a reference, which is then on its way somewhere. -/
theorem take (i : Inv s h env held) (hx : x ∈ s.bound) (t : Taken s s' x) :
    ∃ l c, env x = some l ∧ h[l]? = some (some c) ∧ c.shell = false ∧
      Inv s' h env fun m => held m + [l].count m := by
  rcases t with ⟨hp, rfl⟩ | ⟨ho, rfl⟩
  · obtain ⟨l, c, h1, h2, h3⟩ := i.plainCell x hp
    have hs := (i.counted.plain l c h2 h3).2
    refine ⟨l, c, h1, h2, hs, i.heap (Rest.refl h) ⟨fun m hm => ?_, i.counted.plain⟩⟩
    by_cases hml : m = l
    · subst hml; exact ⟨c, h2, hs, .inl h3⟩
    · have : [l].count m = 0 := by simp [List.count_eq_zero]; exact hml
      obtain ⟨d, g1, g2, g3⟩ := i.counted.covered m (by omega)
      exact ⟨d, g1, g2, g3.imp id (by omega)⟩
  · obtain ⟨l, c, h1, h2, h3⟩ := i.live (.own ho)
    refine ⟨l, c, h1, h2, h3, i.change rfl rfl rfl rfl rfl (fun y hy => ?_) (fun _ _ h => h) rfl
      (fun l c hc => ⟨c, hc, rfl, rfl, rfl⟩) (fun l c hc hp => ⟨c, hc, hp⟩) ?_
      (fun _ _ _ _ _ _ _ _ hp => .inl hp) (fun _ => .inr) i.shell i.shellOne⟩
    · by_cases hyx : y = x
      · subst hyx; exact .own ho
      · exact .own (by simpa [update, hyx] using hy)
    · refine i.counted.mono fun m => ?_
      have := ownRefs_update (own := s.own) (env := env) (s.own x - 1) i.nodup hx m
      by_cases hm : l = m
      · subst hm; simp [h1] at this ⊢; omega
      · have h0 : [l].count m = 0 := by simp [List.count_eq_zero]; exact Ne.symm hm
        have : ¬ env x = some m := by rw [h1]; simpa using hm
        simp_all

theorem giveAll (xs : List Var) (i : Inv s h env held)
    (g : xs.foldlM (State.give .sound) s = .ok s') :
    ∃ ls, readAll h env xs = .ok ls ∧ ls.length = xs.length ∧
      Inv s' h env fun m => held m + ls.count m := by
  induction xs generalizing s held with
  | nil =>
    simp [pure, Except.pure] at g; subst g
    exact ⟨[], rfl, rfl, i.congr (by simp)⟩
  | cons x xs ih =>
    rw [List.foldlM_cons] at g
    cases hg : s.give .sound x with
    | error e => simp [hg, bind, Except.bind] at g
    | ok s1 =>
      simp only [hg, bind, Except.bind] at g
      obtain ⟨hx, t⟩ := give_ok hg
      obtain ⟨l, c, h1, h2, h3, i1⟩ := i.take hx t
      obtain ⟨ls, g1, g2, i2⟩ := ih i1 g
      refine ⟨l :: ls, ?_, by simp [g2], i2.congr fun m => ?_⟩
      · simp [readAll, lookup, h1, Heap.get, h2, h3, g1, bind, Except.bind, pure, Except.pure]
      · have := count_cons_split l ls m; omega

theorem readAll_ok (xs : List Var) (i : Inv s h env held) (r : xs.forM s.read = .ok ()) :
    ∃ ls, readAll h env xs = .ok ls := by
  induction xs with
  | nil => exact ⟨[], rfl⟩
  | cons x xs ih =>
    change (s.read x >>= fun _ => xs.forM s.read) = .ok () at r
    cases hr : s.read x with
    | error e => simp [hr, bind, Except.bind] at r
    | ok u =>
      simp only [hr, bind, Except.bind] at r
      obtain ⟨l, c, h1, h2, h3⟩ := i.live (i.read_reach hr)
      obtain ⟨ls, hl⟩ := ih r
      exact ⟨l :: ls, by
        simp [readAll, lookup, h1, Heap.get, h2, h3, hl, bind, Except.bind, pure, Except.pure]⟩

theorem release (i : Inv s h env fun m => held m + ls.count m) :
    ∃ h', Aether.release h ls = .ok h' ∧ Inv s h' env held ∧ Rest h h' := by
  obtain ⟨h', h1, h2, h3⟩ := release_ok h ls (fun m => ownRefs s.own env s.bound m + held m)
    (i.counted.mono fun m => by omega)
  exact ⟨h', h1, i.heap h3 h2, h3⟩

theorem dup (i : Inv s h env held) (r : Reach s h env x) (hl : env x = some l) {c : Cell}
    (hc : h[l]? = some (some c)) :
    Inv { s with own := update s.own x (s.own x + 1) }
      (h.set l (some { c with count := c.count + 1 })) env held := by
  have hlt := lt_of_getElem? hc
  have hs : c.shell = false := by
    obtain ⟨m, d, h1, h2, h3⟩ := i.live r
    rw [hl] at h1; cases h1; rw [hc] at h2; cases h2; exact h3
  have at_l (m : Loc) (d : Cell) (hd : h[m]? = some (some d)) :
      ∃ e, (h.set l (some { c with count := c.count + 1 }))[m]? = some (some e) ∧
        e.plain = d.plain ∧ e.shell = d.shell := by
    by_cases hml : m = l
    · subst hml; rw [hc] at hd; cases hd
      exact ⟨{ c with count := c.count + 1 }, by simp [hlt], rfl, rfl⟩
    · exact ⟨d, by rw [List.getElem?_set_ne (Ne.symm hml)]; exact hd, rfl, rfl⟩
  refine i.change rfl rfl rfl rfl rfl (fun y hy => ?_) (fun _ _ h => h) (by simp)
    (fun m d hd => ?_) (fun m d hd hp => ?_) ?_ (fun _ _ _ _ _ _ _ _ hp => .inl hp)
    (fun _ => .inr) (fun y hy => ?_) (fun y z m d hy hz h1 h2 h3 h4 => ?_)
  · by_cases hyx : y = x
    · subst hyx; exact r
    · exact .own (by simpa [update, hyx] using hy)
  · obtain ⟨e, h1, h2, h3, -, h5⟩ := same_recount hc m d hd; exact ⟨e, h1, h2, h3, h5⟩
  · obtain ⟨e, h1, h2, -⟩ := at_l m d hd; exact ⟨e, h1, h2.trans hp⟩
  · have up (m : Loc) := ownRefs_update (own := s.own) (env := env) (s.own x + 1) i.nodup
      (i.reach_bound r) m
    refine i.counted.recount hc hs ?_ fun m hm => ?_
    · by_cases hp : c.plain = true
      · exact .inl hp
      · right
        change ownRefs (update s.own x (s.own x + 1)) env s.bound l + held l + heapRefs h l ≤ _
        have := up l; simp [hl] at this
        by_cases h0 : 0 < ownRefs s.own env s.bound l + held l + heapRefs h l
        · obtain ⟨d, h1, -, h3⟩ := i.counted.covered l h0
          rw [hc] at h1; cases h1; simp [hp] at h3; omega
        · omega
    · have := up m
      have hne : ¬ env x = some m := by rw [hl]; simpa using Ne.symm hm
      simp [hne] at this
      change ownRefs (update s.own x (s.own x + 1)) env s.bound m + held m = _
      omega
  · obtain ⟨m, d, h1, h2, h3⟩ := i.shell y hy
    obtain ⟨e, g1, g2, g3⟩ := at_l m d h2
    exact ⟨m, e, h1, g1, by rw [g2, g3]; exact h3⟩
  · obtain ⟨e, g1, -, -, g4, -⟩ := same_recount hc m d h3
    exact i.shellOne y z m e hy hz h1 h2 g1 (g4 ▸ h4)

/-- Frees the block of a shell. Its fields are already somebody else's. -/
theorem freeShell (i : Inv s h env held) (hx : s.shell x = true) (hl : env x = some l) {c : Cell}
    (hc : h[l]? = some (some c)) (hs : c.shell = true) :
    Inv { s with shell := update s.shell x false } (h.set l none) env held := by
  have off {y : Var} (hy : update s.shell x false y = true) : y ≠ x ∧ s.shell y = true := by
    by_cases hyx : y = x
    · subst hyx; simp [update] at hy
    · exact ⟨hyx, by simpa [update, hyx] using hy⟩
  have hp : c.plain = false := by
    cases h : c.plain with
    | false => rfl
    | true => rw [(i.counted.plain l c hc h).2] at hs; cases hs
  have back (m : Loc) (d : Cell) (hd : (h.set l none)[m]? = some (some d)) :
      m ≠ l ∧ h[m]? = some (some d) := by
    by_cases hml : m = l
    · subst hml; simp [List.getElem?_set] at hd
    · rw [List.getElem?_set_ne (Ne.symm hml)] at hd; exact ⟨hml, hd⟩
  have refs (m : Loc) : heapRefs (h.set l none) m = heapRefs h m := by
    have := heapRefs_set h l none (some c) m hc
    simpa [cellRefs, hs] using this
  refine i.change rfl rfl rfl rfl rfl (fun y hy => .own (show 0 < s.own y from hy))
    (fun _ _ h => h) (by simp) (fun m d hd => ⟨d, (back m d hd).2, rfl, rfl, rfl⟩) (fun m d hd hpd => ⟨d, ?_, hpd⟩)
    ⟨fun m hm => ?_, fun m d hd => i.counted.plain m d (back m d hd).2⟩
    (fun _ _ _ _ _ _ _ _ hp => .inl hp) (fun y hy => .inr (off hy).2) (fun y hy => ?_)
    (fun y z m d hy hz h1 h2 h3 h4 =>
      i.shellOne y z m d (off hy).2 (off hz).2 h1 h2 (back m d h3).2 h4)
  · have : m ≠ l := by rintro rfl; rw [hc] at hd; cases hd; rw [hp] at hpd; cases hpd
    rw [List.getElem?_set_ne (Ne.symm this)]; exact hd
  · rw [refs] at hm ⊢
    obtain ⟨d, h1, h2, h3⟩ := i.counted.covered m hm
    have : m ≠ l := by rintro rfl; rw [hc] at h1; cases h1; rw [hs] at h2; cases h2
    exact ⟨d, by rw [List.getElem?_set_ne (Ne.symm this)]; exact h1, h2, h3⟩
  · obtain ⟨hyx, hy⟩ := off hy
    obtain ⟨m, d, h1, h2, h3⟩ := i.shell y hy
    have : m ≠ l := by
      rintro rfl; exact hyx (i.shellOne y x m c hy hx h1 hl hc hs)
    exact ⟨m, d, h1, by rw [List.getElem?_set_ne (Ne.symm this)]; exact h2, h3⟩

/-- Takes the mark off a shell without touching the heap. -/
theorem unmark (i : Inv s h env held) :
    Inv { s with shell := update s.shell x false } h env held := by
  have off {y : Var} (hy : update s.shell x false y = true) : s.shell y = true := by
    by_cases hyx : y = x
    · subst hyx; simp [update] at hy
    · simpa [update, hyx] using hy
  exact i.change rfl rfl rfl rfl rfl (fun y hy => .own (show 0 < s.own y from hy))
    (fun _ _ h => h) rfl (fun l c hc => ⟨c, hc, rfl, rfl, rfl⟩) (fun l c hc hp => ⟨c, hc, hp⟩) i.counted
    (fun _ _ _ _ _ _ _ _ hp => .inl hp) (fun y hy => .inr (off hy)) (fun y hy => i.shell y (off hy))
    (fun y z l c hy hz => i.shellOne y z l c (off hy) (off hz))

/-- The names an arm's binders pass to on the unique path. -/
def heirs (s : State) (x : Var) : List Var :=
  match s.arm x with
  | some (_, ys) => ys
  | none => []

theorem unique_eq (s : State) (x : Var) : s.unique .sound x = { s with
    own := update (fun y => if y ∈ heirs s x then s.own y + 1 else s.own y) x 0
    parent := fun y => if y = x ∨ y ∈ heirs s x then none else s.parent y
    shell := update s.shell x true } := by
  unfold State.unique heirs update
  simp only [Rules.sound, ite_true]
  cases s.arm x <;> rfl

/-- The unique path of `x`. `h'` is the heap with the mark on its cell, or the
same heap when there is no cell to mark. -/
theorem unique (i : Inv s h env held) (ho : 0 < s.own x) (hl : env x = some l) {c : Cell}
    (hc : h[l]? = some (some c))
    (hk : (c.plain = true ∧ h' = h) ∨ (c.plain = false ∧ c.count ≤ 1 ∧
      h' = h.set l (some { c with shell := true }))) :
    Inv (s.unique .sound x) h' env held := by
  have r : Reach s h env x := .own ho
  have hx := i.reach_bound r
  have hs : c.shell = false := by
    obtain ⟨m, d, h1, h2, h3⟩ := i.live r
    rw [hl] at h1; cases h1; rw [hc] at h2; cases h2; exact h3
  have hlt := lt_of_getElem? hc
  have hfields : (heirs s x).map env = c.fields.map some ∨ heirs s x = [] := by
    unfold heirs
    cases ha : s.arm x with
    | none => exact .inr rfl
    | some a => exact .inl (i.arm x a.1 a.2 l c ha (.inl r) hl hc).2
  have hnd : (heirs s x).Nodup ∧ x ∉ heirs s x ∧ ∀ y, y ∈ heirs s x → y ∈ s.bound := by
    unfold heirs
    cases ha : s.arm x with
    | none => simp
    | some a => exact i.arms x a.1 a.2 ha
  have hheir {y : Var} (hy : y ∈ heirs s x) : Reach s h env y := by
    unfold heirs at hy
    cases ha : s.arm x with
    | none => simp [ha] at hy
    | some a =>
      simp only [ha] at hy
      rcases i.armParent x a.1 a.2 y ha r hy with hp | hp
      · exact .view hp r
      · exact .plain hp
  have own (m : Loc) : ownRefs (s.unique .sound x).own env s.bound m +
      (if env x = some m then s.own x else 0) =
      ownRefs s.own env s.bound m + ((heirs s x).map env).count (some m) := by
    have h1 := ownRefs_update (env := env)
      (own := fun y => if y ∈ heirs s x then s.own y + 1 else s.own y) 0 i.nodup hx m
    simp only [hnd.2.1, ite_false, ite_self] at h1
    rw [unique_eq]
    rw [ownRefs_heirs i.nodup hnd.1 hnd.2.2] at h1
    exact h1
  have cnt (m : Loc) : ((heirs s x).map env).count (some m) ≤ c.fields.count m := by
    rcases hfields with hf | hf
    · rw [hf, count_map_some]; exact Nat.le_refl _
    · simp [hf]
  -- What the heap looks like afterwards.
  have fwd (m : Loc) (d : Cell) (hd : h[m]? = some (some d)) :
      ∃ e, h'[m]? = some (some e) ∧ e.plain = d.plain ∧ (d.shell = true → e.shell = true) := by
    rcases hk with ⟨-, rfl⟩ | ⟨-, -, rfl⟩
    · exact ⟨d, hd, rfl, id⟩
    · by_cases hml : m = l
      · subst hml; rw [hc] at hd; cases hd
        exact ⟨{ c with shell := true }, by simp [hlt], rfl, fun _ => rfl⟩
      · exact ⟨d, by rw [List.getElem?_set_ne (Ne.symm hml)]; exact hd, rfl, id⟩
  have bwd (m : Loc) (d : Cell) (hd : h'[m]? = some (some d)) :
      ∃ e, h[m]? = some (some e) ∧ d.tag = e.tag ∧ d.fields = e.fields ∧ d.plain = e.plain ∧
        (m ≠ l → d = e) := by
    rcases hk with ⟨-, rfl⟩ | ⟨-, -, rfl⟩
    · exact ⟨d, hd, rfl, rfl, rfl, fun _ => rfl⟩
    · by_cases hml : m = l
      · subst hml; simp [hlt] at hd; subst hd
        exact ⟨c, hc, rfl, rfl, rfl, fun h => absurd rfl h⟩
      · rw [List.getElem?_set_ne (Ne.symm hml)] at hd
        exact ⟨d, hd, rfl, rfl, rfl, fun _ => rfl⟩
  have marked {y : Var} (hy : update s.shell x true y = true) (hyx : y ≠ x) : s.shell y = true := by
    simpa [update, hyx] using hy
  -- A shell that was already there is another cell.
  have other {y : Var} {d : Cell} (hy : s.shell y = true) (hyl : env y = some l)
      (hd : h'[l]? = some (some d)) (hds : d.shell = true) : False := by
    obtain ⟨m, e, h1, h2, h3⟩ := i.shell y hy
    rw [hyl] at h1; cases h1; rw [hc] at h2; cases h2
    rcases h3 with h3 | h3
    · rcases hk with ⟨-, rfl⟩ | ⟨hp, -⟩
      · rw [hc] at hd; cases hd; rw [hs] at hds; cases hds
      · rw [hp] at h3; cases h3
    · rw [hs] at h3; cases h3
  have e := unique_eq s x
  have eo : (s.unique .sound x).own =
      update (fun y => if y ∈ heirs s x then s.own y + 1 else s.own y) x 0 := by rw [e]
  have ep : (s.unique .sound x).parent =
      fun y => if y = x ∨ y ∈ heirs s x then none else s.parent y := by rw [e]
  have es : (s.unique .sound x).shell = update s.shell x true := by rw [e]
  refine i.change (by rw [e]) (by rw [e]) (by rw [e]) (by rw [e]) (by rw [e]) (fun y hy => ?_)
    (fun y p hy => ?_) ?_ (fun m d hd => ?_) (fun m d hd hp => ?_) ⟨fun m hm => ?_, ?_⟩
    (fun w t ys y ha rw' rw'' hy hp => ?_) (fun y hy => ?_) (fun y hy => ?_)
    (fun y z m d hy hz h1 h2 h3 h4 => ?_)
  · rw [eo] at hy
    by_cases hyx : y = x
    · subst hyx; exact r
    · by_cases hyh : y ∈ heirs s x
      · exact hheir hyh
      · exact .own (by simpa [update, hyx, hyh] using hy)
  · rw [ep] at hy
    by_cases hh : y = x ∨ y ∈ heirs s x
    · simp [hh] at hy
    · simpa [hh] using hy
  · rcases hk with ⟨-, rfl⟩ | ⟨-, -, rfl⟩ <;> simp
  · obtain ⟨e, h1, h2, h3, h4, -⟩ := bwd m d hd; exact ⟨e, h1, h2, h3, h4⟩
  · obtain ⟨e, h1, h2, -⟩ := fwd m d hd; exact ⟨e, h1, h2.trans hp⟩
  · have ho := own m
    have hn := cnt m
    rcases hk with ⟨hp, rfl⟩ | ⟨hp, hn1, rfl⟩
    · have hf := (i.counted.plain l c hc hp).1
      simp [hf] at hn
      obtain ⟨d, h1, h2, h3⟩ := i.counted.covered m (by omega)
      exact ⟨d, h1, h2, h3.imp id (by omega)⟩
    · have hr := heapRefs_set h l (some { c with shell := true }) (some c) m hc
      simp [cellRefs, hs] at hr
      by_cases hml : m = l
      · subst hml
        simp [hl] at ho
        have := own_le_ownRefs (own := s.own) hx hl
        obtain ⟨d, h1, -, h3⟩ := i.counted.covered m (by omega)
        rw [hc] at h1; cases h1; simp [hp] at h3
        omega
      · obtain ⟨d, h1, h2, h3⟩ := i.counted.covered m (by omega)
        exact ⟨d, by rw [List.getElem?_set_ne (Ne.symm hml)]; exact h1, h2, h3.imp id (by omega)⟩
  · intro m d hd hp
    rcases hk with ⟨-, rfl⟩ | ⟨hpc, -, rfl⟩
    · exact i.counted.plain m d hd hp
    · by_cases hml : m = l
      · subst hml; simp [hlt] at hd; subst hd; simp [hpc] at hp
      · rw [List.getElem?_set_ne (Ne.symm hml)] at hd; exact i.counted.plain m d hd hp
  · -- `w` can still be read, so its cell refers to `y`. If `y` were `x`, that is a second
    -- reference to it; if it were an heir of `x`, `w` would be `x`, which can't be read.
    rw [ep]
    rcases hk with ⟨hpc, rfl⟩ | ⟨hpc, hn1, rfl⟩
    · by_cases hyx : y = x
      · subst hyx; exact .inr ⟨l, c, hl, hc, hpc⟩
      · by_cases hyh : y ∈ heirs s x
        · have hf := (i.counted.plain l c hc hpc).1
          rcases hfields with h1 | h1
          · rw [hf] at h1; simp at h1; rw [h1] at hyh; cases hyh
          · rw [h1] at hyh; cases hyh
        · left; simp [hyx, hyh, hp]
    · by_cases hyx : y = x
      · subst hyx
        exfalso
        obtain ⟨m, d, h1, h2, h3⟩ := i.live rw'
        have ha' := (i.arm w t ys m d ha (.inl rw') h1 h2).2
        have hmem : l ∈ d.fields := by
          have : some l ∈ ys.map env := List.mem_map.mpr ⟨y, hy, hl⟩
          rw [ha'] at this; simpa using this
        have hle := cellRefs_le h m (some d) l h2
        have hpos : 0 < d.fields.count l := List.count_pos_iff.mpr hmem
        simp [cellRefs, h3] at hle
        have := own_le_ownRefs (own := s.own) hx hl
        obtain ⟨d', g1, -, g3⟩ := i.counted.covered l (by omega)
        rw [hc] at g1; cases g1; simp [hpc] at g3
        omega
      · by_cases hyh : y ∈ heirs s x
        · have hor : s.parent y = some x ∨ PlainAt h env y := by
            unfold heirs at hyh
            cases hax : s.arm x with
            | none => simp [hax] at hyh
            | some a => simp only [hax] at hyh; exact i.armParent x a.1 a.2 y hax r hyh
          rcases hor with h1 | h1
          · exfalso
            rw [hp] at h1; cases h1
            cases rw'' with
            | own h => rw [eo] at h; simp [update] at h
            | plain h =>
              obtain ⟨m, d, h1, h2, h3⟩ := h
              rw [hl] at h1; cases h1; simp [hlt] at h2; subst h2; simp [hpc] at h3
            | view h _ => rw [ep] at h; simp at h
          · exact .inr h1
        · left; simp [hyx, hyh, hp]
  · rw [es] at hy
    by_cases hyx : y = x
    · subst hyx; exact .inl r
    · exact .inr (marked hy hyx)
  · rw [es] at hy
    by_cases hyx : y = x
    · subst hyx
      rcases hk with ⟨hp, rfl⟩ | ⟨-, -, rfl⟩
      · exact ⟨l, c, hl, hc, .inl hp⟩
      · exact ⟨l, { c with shell := true }, hl, by simp [hlt], .inr rfl⟩
    · obtain ⟨m, d, h1, h2, h3⟩ := i.shell y (marked hy hyx)
      obtain ⟨e, g1, g2, g3⟩ := fwd m d h2
      exact ⟨m, e, h1, g1, h3.imp (g2.trans ·) g3⟩
  · rw [es] at hy hz
    by_cases hyx : y = x
    · by_cases hzx : z = x
      · rw [hyx, hzx]
      · subst hyx; rw [hl] at h1; cases h1
        exact (other (marked hz hzx) h2 h3 h4).elim
    · by_cases hzx : z = x
      · subst hzx; rw [hl] at h2; cases h2
        exact (other (marked hy hyx) h1 h3 h4).elim
      · by_cases hml : m = l
        · subst hml; exact (other (marked hy hyx) h1 h3 h4).elim
        · obtain ⟨e, g1, -, -, -, g5⟩ := bwd m d h3
          have := g5 hml; subst this
          exact i.shellOne y z m d (marked hy hyx) (marked hz hzx) h1 h2 g1 h4

/-! ## Steps that bind a name -/

/-- Binds `y` to a new cell at `l`, where nothing could be read before: past the
end of the heap, or in a block that was freed or is a shell. -/
theorem place (i : Inv s h env held) (hy : y ∉ s.bound) {c : Cell} (hcs : c.shell = false)
    (hs' : s' = { s with
      bound := y :: s.bound, own := update s.own y n, parent := update s.parent y none
      plain := s'.plain })
    (plain : ∀ z, s'.plain z = true → (z = y ∧ c.plain = true) ∨ (z ≠ y ∧ s.plain z = true))
    (hyp : s'.plain y = true → c.plain = true)
    (hn : c.plain = true ∨ n ≤ c.count)
    (hcp : c.plain = true → c.fields = [] ∧ ∀ z, env z ≠ some l)
    (old : ∀ d, h[l]? = some (some d) → d.shell = true)
    (new : h'[l]? = some (some c)) (others : ∀ m, m ≠ l → h'[m]? = h[m]?)
    (refs : ∀ m, heapRefs h' m = heapRefs h m + c.fields.count m)
    (length : h.length ≤ h'.length) (shells : ∀ z, s.shell z = true → env z ≠ some l)
    (hheld : ∀ m, held m = held' m + c.fields.count m) :
    Inv s' h' (env.bind y l) held' := by
  have hb : s'.bound = y :: s.bound := by rw [hs']
  have ho : s'.own = update s.own y n := by rw [hs']
  have hp : s'.parent = update s.parent y none := by rw [hs']
  have ha : s'.arm = s.arm := by rw [hs']
  have hsh : s'.shell = s.shell := by rw [hs']
  have hg : s'.gone = s.gone ∧ s'.loose = s.loose := by rw [hs']; exact ⟨rfl, rfl⟩
  have fr := i.fresh y hy
  have env_y : env.bind y l y = some l := by simp [Env.bind]
  have env_ne {z : Var} (hz : z ≠ y) : env.bind y l z = env z := by simp [Env.bind, hz]
  have ne_of_bound {z : Var} (hz : z ∈ s.bound) : z ≠ y := by rintro rfl; exact hy hz
  have away {z : Var} (r : Reach s h env z) : env z ≠ some l := by
    obtain ⟨m, d, h1, h2, h3⟩ := i.live r
    intro h; rw [h1] at h; cases h
    rw [old d h2] at h3; cases h3
  have back {z : Var} (r : Reach s' h' (env.bind y l) z) (hz : z ≠ y) : Reach s h env z := by
    induction r with
    | @own z h => rw [ho, update_ne _ _ hz] at h; exact .own h
    | @plain z h =>
      obtain ⟨m, d, h1, h2, h3⟩ := h
      rw [env_ne hz] at h1
      by_cases hml : m = l
      · subst hml; rw [new] at h2; cases h2; exact ((hcp h3).2 z h1).elim
      · rw [others m hml] at h2; exact .plain ⟨m, d, h1, h2, h3⟩
    | @view z p h r ih =>
      rw [hp, update_ne _ _ hz] at h
      exact .view h (ih (ne_of_bound (i.parents z p h)))
  have still {z : Var} (h : PlainAt h env z) : PlainAt h' (env.bind y l) z := by
    obtain ⟨m, d, h1, h2, h3⟩ := h
    have hz : z ≠ y := by rintro rfl; rw [fr.2.2.2.2.2] at h1; cases h1
    have hml : m ≠ l := by
      rintro rfl; have := old d h2; rw [(i.counted.plain m d h2 h3).2] at this; cases this
    exact ⟨m, d, by rw [env_ne hz]; exact h1, by rw [others m hml]; exact h2, h3⟩
  have empty : ownRefs s.own env s.bound l + held l + heapRefs h l = 0 := by
    apply Nat.eq_zero_of_not_pos; intro h0
    obtain ⟨d, h1, h2, -⟩ := i.counted.covered l h0
    rw [old d h1] at h2; cases h2
  have own (m : Loc) : ownRefs s'.own (env.bind y l) s'.bound m =
      (if l = m then n else 0) + ownRefs s.own env s.bound m := by
    rw [hb, ho]
    simp only [ownRefs, env_y, update_self, Option.some.injEq]
    rw [ownRefs_congr fun z hz => ⟨update_ne _ _ (ne_of_bound hz), env_ne (ne_of_bound hz)⟩]
  have hlt := lt_of_getElem? new
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ⟨fun m hm => ?_, fun m d hd hpd => ?_⟩, ?_, ?_, ?_, ?_, ?_⟩
  · rw [hb]; exact List.nodup_cons.mpr ⟨hy, i.nodup⟩
  · intro z hz
    rw [hb, List.mem_cons, not_or] at hz
    obtain ⟨h1, h2, h3, h4, h5, h6⟩ := i.fresh z hz.2
    refine ⟨by rw [ho, update_ne _ _ hz.1]; exact h1, ?_, by rw [hp, update_ne _ _ hz.1]; exact h3,
      by rw [ha]; exact h4, by rw [hsh]; exact h5, by rw [env_ne hz.1]; exact h6⟩
    cases h : s'.plain z with
    | false => rfl
    | true =>
      rcases plain z h with h | h
      · exact (hz.1 h.1).elim
      · rw [h2] at h; cases h.2
  · intro z hz
    rw [hb] at hz
    by_cases hzy : z = y
    · subst hzy; exact ⟨l, env_y, hlt⟩
    · obtain ⟨m, h1, h2⟩ := i.located z (by simpa [hzy] using hz)
      exact ⟨m, by rw [env_ne hzy]; exact h1, Nat.lt_of_lt_of_le h2 length⟩
  · intro z p h
    rw [hb]
    by_cases hzy : z = y
    · subst hzy; rw [hp, update_self] at h; cases h
    · rw [hp, update_ne _ _ hzy] at h; exact List.mem_cons_of_mem _ (i.parents z p h)
  · intro z t ys h
    rw [ha] at h
    obtain ⟨h1, h2, h3⟩ := i.arms z t ys h
    exact ⟨h1, h2, fun w hw => by rw [hb]; exact List.mem_cons_of_mem _ (h3 w hw)⟩
  · intro z; rw [hg.1, hg.2]; exact i.strict z
  · intro z h
    rcases plain z h with ⟨rfl, h⟩ | ⟨hz, h⟩
    · exact ⟨l, c, env_y, new, h⟩
    · exact still (i.plainCell z h)
  · simp only [own, refs] at hm ⊢
    have hh := hheld m
    by_cases hml : m = l
    · subst hml
      refine ⟨c, new, hcs, hn.imp id fun hn => ?_⟩
      simp only [ite_true]; omega
    · simp only [Ne.symm hml, ite_false] at hm ⊢
      obtain ⟨d, h1, h2, h3⟩ := i.counted.covered m (by omega)
      exact ⟨d, by rw [others m hml]; exact h1, h2, h3.imp id (by omega)⟩
  · by_cases hml : m = l
    · subst hml; rw [new] at hd; cases hd; exact ⟨(hcp hpd).1, hcs⟩
    · rw [others m hml] at hd; exact i.counted.plain m d hd hpd
  · intro z p k m d h r hk hm hd
    by_cases hzy : z = y
    · subst hzy; rw [hp, update_self] at h; cases h
    · rw [hp, update_ne _ _ hzy] at h
      have hpy := ne_of_bound (i.parents z p h)
      have rp := back r hpy
      rw [env_ne hzy] at hk; rw [env_ne hpy] at hm
      have hml : m ≠ l := fun e => away rp (e ▸ hm)
      rw [others m hml] at hd
      exact i.view z p k m d h rp hk hm hd
  · intro z t ys k d q r hk hd
    rw [ha] at q
    have hzy : z ≠ y := by rintro rfl; rw [fr.2.2.2.1] at q; cases q
    rw [env_ne hzy] at hk
    have rz : Reach s h env z ∨ s.shell z = true := r.imp (back · hzy) (by rw [hsh]; exact id)
    have hkl : k ≠ l := fun e => rz.elim (away · (e ▸ hk)) (shells z · (e ▸ hk))
    rw [others k hkl] at hd
    have := i.arm z t ys k d q rz hk hd
    refine ⟨this.1, ?_⟩
    rw [← this.2]
    exact List.map_congr_left fun w hw => env_ne (ne_of_bound ((i.arms z t ys q).2.2 w hw))
  · intro z t ys w h r hw
    rw [ha] at h
    have hzy : z ≠ y := by rintro rfl; rw [fr.2.2.2.1] at h; cases h
    rw [hp, update_ne _ _ (ne_of_bound ((i.arms z t ys h).2.2 w hw))]
    exact (i.armParent z t ys w h (back r hzy) hw).imp id still
  · intro z h
    rw [hsh] at h
    obtain ⟨m, d, h1, h2, h3⟩ := i.shell z h
    have hzy : z ≠ y := by rintro rfl; rw [fr.2.2.2.2.2] at h1; cases h1
    have hml : m ≠ l := by rintro rfl; exact shells z h h1
    exact ⟨m, d, by rw [env_ne hzy]; exact h1, by rw [others m hml]; exact h2, h3⟩
  · intro z w m d hz hw h1 h2 h3 h4
    rw [hsh] at hz hw
    have hzy : z ≠ y := by rintro rfl; rw [fr.2.2.2.2.1] at hz; cases hz
    have hwy : w ≠ y := by rintro rfl; rw [fr.2.2.2.2.1] at hw; cases hw
    rw [env_ne hzy] at h1; rw [env_ne hwy] at h2
    have hml : m ≠ l := by rintro rfl; exact shells z hz h1
    rw [others m hml] at h3
    exact i.shellOne z w m d hz hw h1 h2 h3 h4

theorem not_at_end (i : Inv s h env held) (z : Var) : env z ≠ some h.length := by
  intro hz
  by_cases hb : z ∈ s.bound
  · obtain ⟨l, h1, h2⟩ := i.located z hb
    rw [hz] at h1; cases h1; exact Nat.lt_irrefl _ h2
  · rw [(i.fresh z hb).2.2.2.2.2] at hz; cases hz

/-- `let y = tag(..)`, with the references its fields need on their way. -/
theorem alloc (i : Inv s h env held) (b : s.bind y 1 none = .ok s') {tag : Tag} {ls : List Loc}
    (hheld : ∀ m, held m = held' m + ls.count m) :
    Inv s' (h ++ [some { count := 1, tag, fields := ls }]) (env.bind y h.length) held' := by
  obtain ⟨hy, rfl⟩ := bind_ok b
  refine i.place (n := 1) (c := { count := 1, tag, fields := ls }) hy rfl rfl
    (fun z hz => ?_) (fun hz => ?_) (.inr (Nat.le_refl _)) (fun h => by cases h)
    (fun d hd => ?_) (by simp) (fun m hm => ?_) (fun m => ?_) (by simp)
    (fun z _ => i.not_at_end z) hheld
  · exact .inr ⟨(by rintro rfl; rw [(i.fresh _ hy).2.1] at hz; cases hz), hz⟩
  · rw [(i.fresh _ hy).2.1] at hz; cases hz
  · simp at hd
  · rcases Nat.lt_or_ge m h.length with h1 | h1
    · exact List.getElem?_append_left h1
    · have h2 : h.length + 1 ≤ m := Nat.lt_of_le_of_ne h1 (Ne.symm hm)
      rw [List.getElem?_eq_none h1, List.getElem?_eq_none (by simpa using h2)]
  · simp [heapRefs_append, cellRefs]

/-- `y` needs no count. -/
theorem allocPlain (i : Inv s h env held) (b : s.bind y 0 none = .ok s') :
    Inv { s' with plain := update s'.plain y true }
      (h ++ [some { count := 1, tag := 0, fields := [], plain := true }])
      (env.bind y h.length) held := by
  obtain ⟨hy, rfl⟩ := bind_ok b
  refine i.place (n := 0) (c := { count := 1, tag := 0, fields := [], plain := true }) hy rfl rfl
    (fun z hz => ?_) (fun _ => rfl) (.inl rfl) (fun _ => ⟨rfl, i.not_at_end⟩)
    (fun d hd => ?_) (by simp) (fun m hm => ?_) (fun m => ?_) (by simp)
    (fun z _ => i.not_at_end z) (by simp)
  · by_cases hzy : z = y
    · exact .inl ⟨hzy, rfl⟩
    · exact .inr ⟨hzy, by simpa [update, hzy] using hz⟩
  · simp at hd
  · rcases Nat.lt_or_ge m h.length with h1 | h1
    · exact List.getElem?_append_left h1
    · have h2 : h.length + 1 ≤ m := Nat.lt_of_le_of_ne h1 (Ne.symm hm)
      rw [List.getElem?_eq_none h1, List.getElem?_eq_none (by simpa using h2)]
  · simp [heapRefs_append, cellRefs]

/-- Writes a new cell into a block that was freed or is a shell. -/
theorem overwrite (i : Inv s h env held) (b : s.bind y 1 none = .ok s') {tag : Tag}
    {ls : List Loc} {old : Option Cell} (hl : h[l]? = some old)
    (dead : ∀ d, old = some d → d.shell = true) (shells : ∀ z, s.shell z = true → env z ≠ some l)
    (hheld : ∀ m, held m = held' m + ls.count m) :
    Inv s' (h.set l (some { count := 1, tag, fields := ls })) (env.bind y l) held' := by
  obtain ⟨hy, rfl⟩ := bind_ok b
  have hlt := lt_of_getElem? hl
  refine i.place (n := 1) (c := { count := 1, tag, fields := ls }) hy rfl rfl
    (fun z hz => ?_) (fun hz => ?_) (.inr (Nat.le_refl _)) (fun h => by cases h)
    (fun d hd => ?_) (by simp [hlt]) (fun m hm => ?_) (fun m => ?_) (by simp) shells hheld
  · exact .inr ⟨(by rintro rfl; rw [(i.fresh _ hy).2.1] at hz; cases hz), hz⟩
  · rw [(i.fresh _ hy).2.1] at hz; cases hz
  · rw [hl] at hd; cases hd; exact dead d rfl
  · exact List.getElem?_set_ne (Ne.symm hm)
  · have := heapRefs_set h l (some { count := 1, tag, fields := ls }) old m hl
    have h0 : cellRefs old m = 0 := by
      cases old with
      | none => rfl
      | some d => simp [cellRefs, dead d rfl]
    rw [h0] at this; simpa [cellRefs] using this

/-- Binds `y` as a view into `x`. -/
theorem bindView (i : Inv s h env held) (b : s.bind y 0 (some x) = .ok s') {k : Loc} {c : Cell}
    (hx : x ∈ s.bound) (hk : env x = some k) (hc : h[k]? = some (some c))
    (hl : l < h.length) (hf : l = k ∨ l ∈ c.fields) : Inv s' h (env.bind y l) held := by
  obtain ⟨hy, rfl⟩ := bind_ok b
  have fr := i.fresh y hy
  have env_y : env.bind y l y = some l := by simp [Env.bind]
  have env_ne {z : Var} (hz : z ≠ y) : env.bind y l z = env z := by simp [Env.bind, hz]
  have ne_of_bound {z : Var} (hz : z ∈ s.bound) : z ≠ y := by rintro rfl; exact hy hz
  have back {z : Var} (r : Reach { s with
      bound := y :: s.bound, own := update s.own y 0, parent := update s.parent y (some x) }
      h (env.bind y l) z) (hz : z ≠ y) : Reach s h env z := by
    induction r with
    | @own z h => exact .own (by simpa [update, hz] using h)
    | @plain z h =>
      obtain ⟨m, d, h1, h2, h3⟩ := h
      rw [env_ne hz] at h1; exact .plain ⟨m, d, h1, h2, h3⟩
    | @view z p h r ih =>
      have h : s.parent z = some p := by simpa [update, hz] using h
      exact .view h (ih (ne_of_bound (i.parents z p h)))
  have still {z : Var} (q : PlainAt h env z) : PlainAt h (env.bind y l) z := by
    obtain ⟨m, d, h1, h2, h3⟩ := q
    have hz : z ≠ y := by rintro rfl; rw [fr.2.2.2.2.2] at h1; cases h1
    exact ⟨m, d, by rw [env_ne hz]; exact h1, h2, h3⟩
  refine ⟨List.nodup_cons.mpr ⟨hy, i.nodup⟩, ?_, ?_, ?_, ?_, i.strict, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · intro z hz
    rw [List.mem_cons, not_or] at hz
    obtain ⟨h1, h2, h3, h4, h5, h6⟩ := i.fresh z hz.2
    exact ⟨by simpa [update, hz.1] using h1, h2, by simpa [update, hz.1] using h3, h4, h5,
      by rw [env_ne hz.1]; exact h6⟩
  · intro z hz
    by_cases hzy : z = y
    · subst hzy; exact ⟨l, env_y, hl⟩
    · rw [env_ne hzy]; exact i.located z (by simpa [hzy] using hz)
  · intro z p h
    by_cases hzy : z = y
    · subst hzy; simp [update] at h; subst h; exact List.mem_cons_of_mem _ hx
    · exact List.mem_cons_of_mem _ (i.parents z p (by simpa [update, hzy] using h))
  · intro z t ys h
    obtain ⟨h1, h2, h3⟩ := i.arms z t ys h
    exact ⟨h1, h2, fun w hw => List.mem_cons_of_mem _ (h3 w hw)⟩
  · intro z h; exact still (i.plainCell z h)
  · refine i.counted.mono fun m => ?_
    simp only [ownRefs, update_self, ite_self, Nat.zero_add]
    rw [ownRefs_congr (own' := s.own) (env' := env)
      fun z hz => ⟨update_ne _ _ (ne_of_bound hz), env_ne (ne_of_bound hz)⟩]
    exact Nat.le_refl _
  · intro z p j m d h r hj hm hd
    by_cases hzy : z = y
    · subst hzy; simp [update] at h; subst h
      rw [env_y] at hj; cases hj
      rw [env_ne (ne_of_bound hx), hk] at hm; cases hm
      rw [hc] at hd; cases hd; exact hf
    · have h : s.parent z = some p := by simpa [update, hzy] using h
      have hpy := ne_of_bound (i.parents z p h)
      rw [env_ne hzy] at hj; rw [env_ne hpy] at hm
      exact i.view z p j m d h (back r hpy) hj hm hd
  · intro z t ys j d h r hj hd
    have hzy : z ≠ y := by rintro rfl; rw [fr.2.2.2.1] at h; cases h
    rw [env_ne hzy] at hj
    have := i.arm z t ys j d h (r.imp (back · hzy) id) hj hd
    refine ⟨this.1, ?_⟩
    rw [← this.2]
    exact List.map_congr_left fun w hw => env_ne (ne_of_bound ((i.arms z t ys h).2.2 w hw))
  · intro z t ys w h r hw
    have hzy : z ≠ y := by rintro rfl; rw [fr.2.2.2.1] at h; cases h
    have hwy := ne_of_bound ((i.arms z t ys h).2.2 w hw)
    exact (i.armParent z t ys w h (back r hzy) hw).imp (by simp [update, hwy]) still
  · intro z h
    obtain ⟨m, d, h1, h2, h3⟩ := i.shell z h
    have hzy : z ≠ y := by rintro rfl; rw [fr.2.2.2.2.2] at h1; cases h1
    exact ⟨m, d, by rw [env_ne hzy]; exact h1, h2, h3⟩
  · intro z w m d hz hw h1 h2 h3 h4
    have hzy : z ≠ y := by rintro rfl; rw [fr.2.2.2.2.1] at hz; cases hz
    have hwy : w ≠ y := by rintro rfl; rw [fr.2.2.2.2.1] at hw; cases hw
    rw [env_ne hzy] at h1; rw [env_ne hwy] at h2
    exact i.shellOne z w m d hz hw h1 h2 h3 h4

/-- Binds an arm's names to the fields of `x`. -/
theorem bindViews (ys : List Var) (ls : List Loc) (i : Inv s h env held)
    (b : ys.foldlM (fun s y => s.bind y 0 (some x)) s = .ok s') {k : Loc} {c : Cell}
    (hx : x ∈ s.bound) (hk : env x = some k) (hc : h[k]? = some (some c))
    (hlen : ls.length = ys.length) (hls : ∀ l, l ∈ ls → l < h.length ∧ l ∈ c.fields) :
    Inv s' h (env.bindAll ys ls) held ∧ ys.Nodup ∧ (∀ y, y ∈ ys → y ∉ s.bound) ∧
      (∀ y, y ∈ ys → y ∈ s'.bound ∧ s'.parent y = some x) ∧
      ys.map (env.bindAll ys ls) = ls.map some ∧
      ∀ z, z ∈ s.bound → z ∈ s'.bound ∧ env.bindAll ys ls z = env z ∧ s'.parent z = s.parent z := by
  induction ys generalizing s env ls with
  | nil =>
    simp [pure, Except.pure] at b; subst b
    cases ls with
    | cons _ _ => simp at hlen
    | nil => exact ⟨i, by simp, by simp, by simp, rfl, fun z hz => ⟨hz, rfl, rfl⟩⟩
  | cons y ys ih =>
    cases ls with
    | nil => simp at hlen
    | cons l ls =>
      rw [List.foldlM_cons] at b
      cases hb : s.bind y 0 (some x) with
      | error e => simp [hb, bind, Except.bind] at b
      | ok s1 =>
        simp only [hb, bind, Except.bind] at b
        have hl := hls l (by simp)
        have i1 := i.bindView hb hx hk hc hl.1 (.inr hl.2)
        obtain ⟨hy, hs1⟩ := bind_ok hb
        have hb1 : s1.bound = y :: s.bound := by rw [hs1]
        have hp1 : s1.parent = update s.parent y (some x) := by rw [hs1]
        have hxy : x ≠ y := by rintro rfl; exact hy hx
        have env_ne {z : Var} (hz : z ≠ y) : env.bind y l z = env z := by simp [Env.bind, hz]
        obtain ⟨g1, g2, g3, g4, g5, g6⟩ := ih ls i1 b (by simp [hb1, hx])
          (by rw [env_ne hxy]; exact hk) (by simpa using hlen) fun l h => hls l (by simp [h])
        have at_y := g6 y (by simp [hb1])
        refine ⟨g1, List.nodup_cons.mpr ⟨fun h => g3 y h (by simp [hb1]), g2⟩, ?_, ?_, ?_, ?_⟩
        · intro z hz
          rcases List.mem_cons.mp hz with rfl | hz
          · exact hy
          · intro h; exact g3 z hz (by simp [hb1, h])
        · intro z hz
          rcases List.mem_cons.mp hz with rfl | hz
          · exact ⟨at_y.1, by rw [at_y.2.2, hp1, update_self]⟩
          · exact g4 z hz
        · simp only [Env.bindAll, List.map_cons, g5, at_y.2.1]
          simp [Env.bind]
        · intro z hz
          have hzy : z ≠ y := by rintro rfl; exact hy hz
          obtain ⟨k1, k2, k3⟩ := g6 z (by simp [hb1, hz])
          exact ⟨k1, by rw [Env.bindAll, k2, env_ne hzy], by rw [k3, hp1, update_ne _ _ hzy]⟩

/-- Records the arm that matched `x`. -/
theorem setArm (i : Inv s h env held) {t : Tag} {ys : List Var} {k : Loc} {c : Cell}
    (hx : x ∈ s.bound) (hk : env x = some k) (hc : h[k]? = some (some c)) (nd : ys.Nodup)
    (hxy : x ∉ ys) (hy : ∀ y, y ∈ ys → y ∈ s.bound ∧ s.parent y = some x) (ht : c.tag = t)
    (hf : ys.map env = c.fields.map some) :
    Inv { s with arm := update s.arm x (some (t, ys)) } h env held := by
  have back {z : Var} (r : Reach { s with arm := update s.arm x (some (t, ys)) } h env z) :
      Reach s h env z := by
    refine Reach.back (s := s) (h := h) ?_ ?_ ?_ r
    · exact fun y q => .own q
    · exact fun _ _ q => q
    · exact fun _ d h1 h2 => ⟨d, h1, h2⟩
  have arm_eq {z : Var} {a : Tag × List Var} (h : update s.arm x (some (t, ys)) z = some a) :
      (z = x ∧ a = (t, ys)) ∨ (z ≠ x ∧ s.arm z = some a) := by
    by_cases hz : z = x
    · subst hz; simp [update] at h; exact .inl ⟨rfl, h.symm⟩
    · exact .inr ⟨hz, by simpa [update, hz] using h⟩
  refine ⟨i.nodup, ?_, i.located, i.parents, ?_, i.strict, i.plainCell, i.counted, ?_, ?_, ?_,
    i.shell, i.shellOne⟩
  · intro z hz
    obtain ⟨h1, h2, h3, h4, h5⟩ := i.fresh z hz
    have : z ≠ x := by rintro rfl; exact hz hx
    exact ⟨h1, h2, h3, by simpa [update, this] using h4, h5⟩
  · intro z t' ys' q
    rcases arm_eq q with ⟨rfl, e⟩ | ⟨-, e⟩
    · cases e; exact ⟨nd, hxy, fun y h => (hy y h).1⟩
    · exact i.arms z t' ys' e
  · intro z p l m d hp r; exact i.view z p l m d hp (back r)
  · intro z t' ys' l d q r hl hd
    rcases arm_eq q with ⟨rfl, e⟩ | ⟨-, e⟩
    · cases e; rw [hk] at hl; cases hl; rw [hc] at hd; cases hd; exact ⟨ht, hf⟩
    · exact i.arm z t' ys' l d e (r.imp back id) hl hd
  · intro z t' ys' y q r hy'
    rcases arm_eq q with ⟨rfl, e⟩ | ⟨-, e⟩
    · cases e; exact .inl (hy y hy').2
    · exact i.armParent z t' ys' y e (back r) hy'

/-- `let y = reuse x as tag(..)`, after the fields' references were given. The
step gives back a heap that holds the new cell, wherever it was put. -/
theorem reuse {s1 s2 : State} {ls : List Loc} (i : Inv s h env fun m => ls.count m) {tag : Tag}
    {ys : List Var} (ha : s.arm x = some (tag, ys)) (hlen : ys.length = ls.length)
    (r : (s.shell x = true ∧ s1 = { s with shell := update s.shell x false }) ∨
      (s.shell x = false ∧ s.release .sound x = .ok s1))
    (b : s1.bind y 1 none = .ok s2) :
    ∃ l h' k, env x = some l ∧ reuseCell h l tag ls = .ok (h', k) ∧
      Inv s2 h' (env.bind y k) fun _ => 0 := by
  have none_held (m : Loc) : ls.count m = 0 + ls.count m := (Nat.zero_add _).symm
  rcases r with ⟨hs, rfl⟩ | ⟨hs, hr⟩
  · obtain ⟨l, c, hl, hc, hk⟩ := i.shell x hs
    have i1 := i.unmark (x := x)
    by_cases hp : c.plain = true
    · -- There was no cell to reuse.
      have hcs := (i.counted.plain l c hc hp).2
      obtain ⟨h', g1, i2, -⟩ := Inv.release (ls := [l]) (held := fun m => ls.count m)
        (i1.heap (Rest.refl h) ⟨fun m hm => (by
          by_cases hml : m = l
          · subst hml; exact ⟨c, hc, hcs, .inl hp⟩
          · have : [l].count m = 0 := by simp [List.count_eq_zero]; exact hml
            obtain ⟨d, q1, q2, q3⟩ := i1.counted.covered m (by omega)
            exact ⟨d, q1, q2, q3.imp id (by omega)⟩), i1.counted.plain⟩)
      refine ⟨l, _, _, hl, ?_, i2.alloc (tag := tag) b none_held⟩
      simp [reuseCell, hc, hcs, hp, g1, bind, Except.bind, pure, Except.pure]
    · have hcs : c.shell = true := hk.resolve_left hp
      have hf := (i.arm x tag ys l c ha (.inr hs) hl hc).2
      have hcl : c.fields.length = ls.length := by
        have := congrArg List.length hf; simp at this; omega
      refine ⟨l, _, _, hl, ?_, i1.overwrite (tag := tag) b hc (fun d hd => by cases hd; exact hcs)
        (fun z hz hzl => ?_) none_held⟩
      · simp [reuseCell, hc, hcs, hcl, pure, Except.pure]
      · by_cases hzx : z = x
        · subst hzx; simp [update] at hz
        · exact hzx (i.shellOne z x l c (by simpa [update, hzx] using hz) hs hzl hl hc hcs)
  · obtain ⟨hx, t⟩ := release_taken hr
    have rx : Reach s h env x := by
      rcases t with ⟨hp, -⟩ | ⟨ho, -⟩
      · exact .plain (i.plainCell x hp)
      · exact .own ho
    obtain ⟨l, c, hl, hc, hcs, i1⟩ := i.take hx t
    by_cases hu : c.plain = false ∧ c.count ≤ 1
    · have hf := (i.arm x tag ys l c ha (.inl rx) hl hc).2
      have hcl : c.fields.length = ls.length := by
        have := congrArg List.length hf; simp at this; omega
      obtain ⟨h', g1, g2, g3, g4⟩ := release_last h l c
        (fun m => ownRefs s1.own env s1.bound m + ls.count m)
        (i1.counted.mono fun m => by omega) hc hu.1 hu.2
      refine ⟨l, _, _, hl, ?_, (i1.heap g3 g2).overwrite (tag := tag) b g4 (fun d hd => by cases hd)
        (fun z hz hzl => ?_) none_held⟩
      · simp [reuseCell, hc, hcs, hu, hcl, g1, bind, Except.bind, pure, Except.pure]
      · obtain ⟨m, d, q1, q2, q3⟩ := i1.shell z hz
        rw [hzl] at q1; cases q1; rw [hc] at q2; cases q2
        rcases q3 with q3 | q3
        · rw [hu.1] at q3; cases q3
        · rw [hcs] at q3; cases q3
    · obtain ⟨h', g1, i2, -⟩ := i1.release
      refine ⟨l, _, _, hl, ?_, i2.alloc (tag := tag) b none_held⟩
      simp only [reuseCell, hc, hcs, Bool.false_eq_true, ite_false, hu, g1, bind, Except.bind,
        pure, Except.pure]

end Inv

/-! ## The theorem -/

theorem get_ok {h : Heap} {l : Loc} {c : Cell} (hc : h[l]? = some (some c))
    (hs : c.shell = false) : h.get l = .ok c := by simp [Heap.get, hc, hs]

/-- From a point that the checker knows and accepts, a plan runs without a fault,
and so does releasing its result. -/
theorem run_ok (e : Expr) (s : State) (h : Heap) (env : Env) (i : Inv s h env fun _ => 0)
    (a : checkFrom .sound s e = .ok ()) :
    ∃ h' r, run h env e = .ok (h', r) ∧ ∃ h'', release h' r.toList = .ok h'' := by
  induction e generalizing s h env with
  | ret x =>
    simp only [checkFrom, bind, Except.bind] at a
    cases hg : s.give .sound x with
    | error e => simp [hg] at a
    | ok s1 =>
      obtain ⟨hx, t⟩ := give_ok hg
      obtain ⟨l, c, h1, h2, h3, i1⟩ := i.take hx t
      obtain ⟨h', g1, -, -⟩ := i1.release
      exact ⟨h, some l, by simp [run, lookup, h1, get_ok h2 h3, bind, Except.bind, pure,
        Except.pure], h', g1⟩
  | stop => exact ⟨h, none, rfl, h, by simp [release, releaseSteps]⟩
  | branch left right ihl ihr =>
    simp only [checkFrom, bind, Except.bind] at a
    cases hl : checkFrom .sound s left with
    | error e => simp [hl] at a
    | ok u =>
      simp only [hl] at a
      obtain ⟨h1, r1, g1, -⟩ := ihl s h env i hl
      obtain ⟨h2, r2, g2, g3⟩ := ihr s h env i a
      exact ⟨h2, r2, by simp [run, g1, g2, bind, Except.bind], g3⟩
  | plain y body ih =>
    simp only [checkFrom, bind, Except.bind] at a
    cases hb : s.bind y 0 none with
    | error e => simp [hb] at a
    | ok s1 => simp only [hb] at a; exact ih _ _ _ (i.allocPlain hb) a
  | view y x body ih =>
    simp only [checkFrom, bind, Except.bind] at a
    cases hr : s.read x with
    | error e => simp [hr] at a
    | ok u =>
      simp only [hr] at a
      cases hb : s.bind y 0 (some x) with
      | error e => simp [hb] at a
      | ok s1 =>
        simp only [hb] at a
        have rx := i.read_reach hr
        obtain ⟨l, c, h1, h2, h3⟩ := i.live rx
        simp only [run, lookup, h1, get_ok h2 h3, bind, Except.bind]
        cases hf : c.fields with
        | nil => exact ih _ _ _ (i.bindView hb (i.reach_bound rx) h1 h2 (lt_of_getElem? h2)
            (.inl rfl)) a
        | cons k ks =>
          have hmem : k ∈ c.fields := by rw [hf]; simp
          exact ih _ _ _ (i.bindView hb (i.reach_bound rx) h1 h2 (i.field_lt h2 h3 hmem)
            (.inr hmem)) a
  | call y takes reads body ih =>
    simp only [checkFrom, bind, Except.bind] at a
    cases h1 : reads.forM s.read with
    | error e => simp [h1] at a
    | ok u =>
      simp only [h1] at a
      cases h2 : takes.forM s.read with
      | error e => simp [h2] at a
      | ok u =>
        simp only [h2] at a
        cases h3 : takes.foldlM (State.give .sound) s with
        | error e => simp [h3] at a
        | ok s1 =>
          simp only [h3] at a
          cases hb : s1.bind y 1 none with
          | error e => simp [hb] at a
          | ok s2 =>
            simp only [hb] at a
            obtain ⟨rs, g1⟩ := i.readAll_ok reads h1
            obtain ⟨ls, g2, -, i1⟩ := i.giveAll takes h3
            obtain ⟨h', g3, i2, -⟩ := i1.release
            simp only [run, g1, g2, g3, bind, Except.bind]
            exact ih _ _ _ (i2.alloc hb (by simp)) a
  | con y tag xs body ih =>
    simp only [checkFrom, bind, Except.bind] at a
    cases h3 : xs.foldlM (State.give .sound) s with
    | error e => simp [h3] at a
    | ok s1 =>
      simp only [h3] at a
      cases hb : s1.bind y 1 none with
      | error e => simp [hb] at a
      | ok s2 =>
        simp only [hb] at a
        obtain ⟨ls, g2, -, i1⟩ := i.giveAll xs h3
        simp only [run, g2, bind, Except.bind]
        exact ih _ _ _ (i1.alloc hb fun _ => rfl) a
  | reuse y token tag xs body ih =>
    simp only [checkFrom, bind, Except.bind] at a
    cases h3 : xs.foldlM (State.give .sound) s with
    | error e => simp [h3] at a
    | ok s1 =>
      simp only [h3] at a
      obtain ⟨ls, g2, hlen, i1⟩ := i.giveAll xs h3
      have i1 := i1.congr (held' := fun m => ls.count m) fun m => by simp
      cases ha : s1.arm token with
      | none => simp [ha] at a
      | some p =>
        obtain ⟨t, ys⟩ := p
        by_cases hm : t = tag ∧ ys.length = xs.length
        · obtain ⟨rfl, hy⟩ := hm
          simp only [ha, hy, and_self, decide_true, Bool.not_true, Bool.false_eq_true, ite_false]
            at a
          have finish {s2 s3 : State}
              (r : (s1.shell token = true ∧ s2 = { s1 with shell := update s1.shell token false }) ∨
                (s1.shell token = false ∧ s1.release .sound token = .ok s2))
              (hb : s2.bind y 1 none = .ok s3) (a : checkFrom .sound s3 body = .ok ()) :
              ∃ h' r, run h env (.reuse y token t xs body) = .ok (h', r) ∧
                ∃ h'', release h' r.toList = .ok h'' := by
            obtain ⟨l, h', k, q1, q2, i2⟩ := i1.reuse ha (by omega) r hb
            simp only [run, g2, lookup, q1, q2, bind, Except.bind]
            exact ih _ _ _ i2 a
          cases hs : s1.shell token with
          | true =>
            simp only [hs, ite_true, pure, Except.pure] at a
            split at a
            · cases a
            · rename_i s3 hb; exact finish (.inl ⟨hs, rfl⟩) hb a
          | false =>
            simp only [hs, Bool.false_eq_true, ite_false] at a
            cases hr : s1.release .sound token with
            | error e => simp [hr] at a
            | ok s2 =>
              simp only [hr] at a
              simp only [Rules.sound, ite_true, pure, Except.pure] at a
              split at a
              · cases a
              · rename_i s3 hb; exact finish (.inr ⟨hs, hr⟩) hb a
        · have : ¬(t = tag ∧ ys.length = xs.length) := hm
          simp [ha, this] at a
  | matchOn x tag ys hit miss ihh ihm =>
    simp only [checkFrom, bind, Except.bind] at a
    cases hr : s.read x with
    | error e => simp [hr] at a
    | ok u =>
      simp only [hr] at a
      cases hb : ys.foldlM (fun s y => s.bind y 0 (some x)) s with
      | error e => simp [hb] at a
      | ok s1 =>
        simp only [hb] at a
        cases hh : checkFrom .sound { s1 with arm := update s1.arm x (some (tag, ys)) } hit with
        | error e => simp [hh] at a
        | ok u =>
          simp only [hh] at a
          have rx := i.read_reach hr
          have hx := i.reach_bound rx
          obtain ⟨l, c, h1, h2, h3⟩ := i.live rx
          simp only [run, lookup, h1, get_ok h2 h3, bind, Except.bind]
          split
          · rename_i hm
            obtain ⟨g1, g2, g3, g4, g5, g6⟩ := i.bindViews ys c.fields hb hx h1 h2 hm.2
              fun k hk => ⟨i.field_lt h2 h3 hk, hk⟩
            exact ihh _ _ _ (g1.setArm (g6 x hx).1 (by rw [(g6 x hx).2.1]; exact h1) h2 g2
              (fun hxy => g3 x hxy hx) g4 hm.1 g5) hh
          · exact ihm _ _ _ i a
  | dup x body ih =>
    simp only [checkFrom, bind, Except.bind] at a
    cases hr : s.read x with
    | error e => simp [hr] at a
    | ok u =>
      simp only [hr] at a
      have rx := i.read_reach hr
      obtain ⟨l, c, h1, h2, h3⟩ := i.live rx
      simp only [run, lookup, h1, get_ok h2 h3, bind, Except.bind]
      exact ih _ _ _ (i.dup rx h1 h2) a
  | drop x body ih =>
    simp only [checkFrom, bind, Except.bind] at a
    cases hr : s.release .sound x with
    | error e => simp [hr] at a
    | ok s1 =>
      simp only [hr] at a
      obtain ⟨hx, t⟩ := release_taken hr
      obtain ⟨l, c, h1, -, -, i1⟩ := i.take hx t
      obtain ⟨h', g1, i2, -⟩ := i1.release
      simp only [run, lookup, h1, g1, bind, Except.bind]
      exact ih _ _ _ i2 a
  | freeShell x body ih =>
    simp only [checkFrom] at a
    split at a
    · rename_i hs
      obtain ⟨l, c, h1, h2, h3⟩ := i.shell x hs
      simp only [run, lookup, h1, h2, bind, Except.bind]
      by_cases hp : c.plain = true
      · simp only [hp, ite_true]; exact ih _ _ _ i.unmark a
      · have hcs := h3.resolve_left hp
        simp only [hp, hcs, ite_true]
        exact ih _ _ _ (i.freeShell hs h1 h2 hcs) a
    · cases a
  | dropSpec x unique shared ihu ihs =>
    simp only [checkFrom, bind, Except.bind] at a
    cases hr : s.read x with
    | error e => simp [hr] at a
    | ok u =>
      simp only [hr] at a
      by_cases h0 : s.own x = 0
      · simp [h0] at a
      · simp only [h0, ite_false] at a
        cases hu : checkFrom .sound (s.unique .sound x) unique with
        | error e => simp [hu] at a
        | ok u =>
          simp only [hu] at a
          have ho : 0 < s.own x := Nat.pos_of_ne_zero h0
          obtain ⟨l, c, h1, h2, h3⟩ := i.live (.own ho)
          simp only [run, lookup, h1, get_ok h2 h3, bind, Except.bind]
          by_cases hp : c.plain = true
          · obtain ⟨h', r, g1, -⟩ := ihu _ h env (i.unique ho h1 h2 (.inl ⟨hp, rfl⟩)) hu
            simp only [hp, ite_true, g1]
            exact ihs _ _ _ i a
          · rw [ite_eq_right hp]
            by_cases hn : c.count = 1
            · rw [ite_eq_left hn]
              exact ihu _ _ _ (i.unique ho h1 h2
                (.inr ⟨by simpa using hp, by omega, rfl⟩)) hu
            · rw [ite_eq_right hn]; exact ihs _ _ _ i a

theorem Inv.start : Inv {} [] (fun _ => none) fun _ => 0 := by
  refine ⟨.nil, ?_, ?_, ?_, ?_, ?_, ?_, ⟨?_, ?_⟩, ?_, ?_, ?_, ?_, ?_⟩ <;>
    simp [ownRefs, heapRefs]

/-- **A plan the checker accepts never misuses memory.** Running it, and then
releasing its result, uses no freed cell, frees none twice and misuses no shell. -/
theorem check_sound (e : Expr) (a : check e = true) : fault? e = none := by
  have a : checkFrom .sound {} e = .ok () := by
    unfold check error? at a
    cases h : checkFrom .sound {} e with
    | error err => simp [h] at a
    | ok u => rfl
  obtain ⟨h', r, g1, h'', g2⟩ := run_ok e {} [] _ Inv.start a
  simp [fault?, runMain, g1, g2, bind, Except.bind]

-- The build fails here if the proof ever rests on more than Lean's own axioms, as
-- it would with an unfinished step.
/-- info: 'Aether.check_sound' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms check_sound

end Aether
