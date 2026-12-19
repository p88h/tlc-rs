namespace TlcRs.WitnessMult

def emitCopies {α : Type} (m : Nat) (x : α) : List α :=
  List.replicate m x

theorem emitCopies_length {α : Type} (m : Nat) (x : α) :
    (emitCopies m x).length = m := by
  simp [emitCopies, List.length_replicate]

theorem nested_witness_count {α : Type} (m1 m2 : Nat) (x : α) :
    ((emitCopies m1 ()).flatMap (fun _ => emitCopies m2 x)).length = m1 * m2 := by
  induction m1 with
  | zero => simp [emitCopies]
  | succ k ih =>
    simp only [emitCopies, List.replicate_succ, List.flatMap_cons, List.length_append,
      List.length_replicate] at ih ⊢
    rw [ih, Nat.succ_mul]
    omega

theorem triple_witness_count {α : Type} (m1 m2 m3 : Nat) (x : α) :
    ((emitCopies m1 ()).flatMap (fun _ =>
      (emitCopies m2 ()).flatMap (fun _ => emitCopies m3 x))).length = m1 * (m2 * m3) := by
  induction m1 with
  | zero => simp [emitCopies]
  | succ k ih =>
    have hInner := nested_witness_count m2 m3 x
    simp only [emitCopies, List.replicate_succ, List.flatMap_cons, List.length_append] at ih hInner ⊢
    rw [hInner, ih, Nat.succ_mul]
    omega

end TlcRs.WitnessMult
