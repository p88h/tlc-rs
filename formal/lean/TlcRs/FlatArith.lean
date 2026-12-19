namespace TlcRs.FlatArith

def i32Min : Int := -2147483648
def i32Max : Int := 2147483647

def inI32 (x : Int) : Bool :=
  decide (i32Min ≤ x ∧ x ≤ i32Max)

def divFloor (a b : Int) : Int :=
  Int.fdiv a b

def modPos (a b : Int) : Int :=
  Int.fmod a b

def divFloorI32 (a b : Int) : Option Int :=
  if b == 0 then none
  else if a == i32Min && b == -1 then none
  else
    let q := divFloor a b
    if inI32 q then some q else none

def modPosI32 (a b : Int) : Option Int :=
  if b ≤ 0 then none
  else
    let r := modPos a b
    if inI32 r then some r else none

theorem euclidean_div_mod (a b : Int) (hb : 0 < b) :
    a = b * divFloor a b + modPos a b := by
  have h1 : Int.fdiv a b = Int.ediv a b := Int.fdiv_eq_ediv_of_nonneg a (Int.le_of_lt hb)
  have h2 : Int.fmod a b = Int.emod a b := Int.fmod_eq_emod_of_nonneg a (Int.le_of_lt hb)
  unfold divFloor modPos
  rw [h1, h2]
  exact (Int.mul_ediv_add_emod a b).symm

theorem modPos_range (a b : Int) (hb : 0 < b) :
    0 ≤ modPos a b ∧ modPos a b < b := by
  unfold modPos
  exact ⟨Int.fmod_nonneg_of_pos a hb, Int.fmod_lt_of_pos a hb⟩

theorem divFloorI32_min_neg1_traps :
    divFloorI32 (-2147483648) (-1) = none := by
  decide

theorem divFloorI32_zero_traps (a : Int) :
    divFloorI32 a 0 = none := by
  simp [divFloorI32]

theorem modPosI32_nonpos_traps (a b : Int) (hb : b ≤ 0) :
    modPosI32 a b = none := by
  simp [modPosI32, hb]

def extractBitsAux (fuel : Nat) (bit : Nat) (mask : Nat) : List Nat :=
  match fuel with
  | 0 => []
  | n + 1 =>
    if mask % 2 == 1 then
      bit :: extractBitsAux n (bit + 1) (mask / 2)
    else
      extractBitsAux n (bit + 1) (mask / 2)

def forBits (width mask : Nat) : List Nat :=
  extractBitsAux width 0 mask

def isStrictlyIncreasing : List Nat → Bool
  | [] => true
  | [_] => true
  | a :: b :: rest => (a < b) && isStrictlyIncreasing (b :: rest)

theorem extractBitsAux_ge (fuel bit mask x : Nat) (hx : x ∈ extractBitsAux fuel bit mask) :
    bit ≤ x := by
  induction fuel generalizing bit mask with
  | zero => cases hx
  | succ n ih =>
    unfold extractBitsAux at hx
    by_cases h : (mask % 2 == 1)
    · simp only [h, ite_true, List.mem_cons] at hx
      cases hx with
      | inl heq => subst heq; exact Nat.le_refl _
      | inr htail => exact Nat.le_trans (Nat.le_succ bit) (ih (bit + 1) (mask / 2) htail)
    · simp only [h] at hx
      exact Nat.le_trans (Nat.le_succ bit) (ih (bit + 1) (mask / 2) hx)

theorem extractBitsAux_strictly_increasing (fuel bit mask : Nat) :
    isStrictlyIncreasing (extractBitsAux fuel bit mask) = true := by
  induction fuel generalizing bit mask with
  | zero => rfl
  | succ n ih =>
    unfold extractBitsAux
    by_cases h : (mask % 2 == 1)
    · simp only [h, ite_true]
      have hTail := ih (bit + 1) (mask / 2)
      cases ht : extractBitsAux n (bit + 1) (mask / 2) with
      | nil => rfl
      | cons y ys =>
        have hy : bit + 1 ≤ y := extractBitsAux_ge n (bit + 1) (mask / 2) y (by simp [ht])
        have hlt : bit < y := hy
        have hTail' : isStrictlyIncreasing (y :: ys) = true := by simpa [ht] using hTail
        simp [isStrictlyIncreasing, hlt, hTail']
    · simp only [h]
      exact ih (bit + 1) (mask / 2)

theorem forBits_strictly_increasing (width mask : Nat) :
    isStrictlyIncreasing (forBits width mask) = true :=
  extractBitsAux_strictly_increasing width 0 mask

end TlcRs.FlatArith
