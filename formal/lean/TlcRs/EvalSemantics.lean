namespace TlcRs.EvalSemantics

inductive ErrCode where
  | divByZero
  | modNonPos
  | outOfDomain (arg : Int)
  | unboundVar (id : Nat)
deriving DecidableEq, Repr

inductive Outcome where
  | val (n : Int)
  | err (code : ErrCode)
deriving DecidableEq, Repr

abbrev Trace := List Int
abbrev Result := Outcome × Trace

inductive Expr where
  | lit (n : Int)
  | var (id : Nat)
  | add (a b : Expr)
  | div (a b : Expr)
  | mod (a b : Expr)
  | ifThenElse (cond t f : Expr)
  | andSC (a b : Expr)
  | orSC (a b : Expr)
  | impliesSC (a b : Expr)
  | printVal (tag : Int) (body : Expr)
deriving DecidableEq, Repr

abbrev Env := Nat → Outcome

def evalCBN (env : Env) : Expr → Result
  | .lit n => (.val n, [])
  | .var id => (env id, [])
  | .add a b =>
    match evalCBN env a with
    | (.err e, ta) => (.err e, ta)
    | (.val va, ta) =>
      match evalCBN env b with
      | (.err e, tb) => (.err e, ta ++ tb)
      | (.val vb, tb) => (.val (va + vb), ta ++ tb)
  | .div a b =>
    match evalCBN env a with
    | (.err e, ta) => (.err e, ta)
    | (.val va, ta) =>
      match evalCBN env b with
      | (.err e, tb) => (.err e, ta ++ tb)
      | (.val vb, tb) =>
        if vb == 0 then (.err .divByZero, ta ++ tb)
        else (.val (Int.fdiv va vb), ta ++ tb)
  | .mod a b =>
    match evalCBN env a with
    | (.err e, ta) => (.err e, ta)
    | (.val va, ta) =>
      match evalCBN env b with
      | (.err e, tb) => (.err e, ta ++ tb)
      | (.val vb, tb) =>
        if vb ≤ 0 then (.err .modNonPos, ta ++ tb)
        else (.val (Int.fmod va vb), ta ++ tb)
  | .ifThenElse c t f =>
    match evalCBN env c with
    | (.err e, tc) => (.err e, tc)
    | (.val vc, tc) =>
      let (res, tb) := if vc != 0 then evalCBN env t else evalCBN env f
      (res, tc ++ tb)
  | .andSC a b =>
    match evalCBN env a with
    | (.err e, ta) => (.err e, ta)
    | (.val 0, ta) => (.val 0, ta)
    | (.val _, ta) =>
      let (res, tb) := evalCBN env b
      (res, ta ++ tb)
  | .orSC a b =>
    match evalCBN env a with
    | (.err e, ta) => (.err e, ta)
    | (.val 0, ta) =>
      let (res, tb) := evalCBN env b
      (res, ta ++ tb)
    | (.val _, ta) => (.val 1, ta)
  | .impliesSC a b =>
    match evalCBN env a with
    | (.err e, ta) => (.err e, ta)
    | (.val 0, ta) => (.val 1, ta)
    | (.val _, ta) =>
      let (res, tb) := evalCBN env b
      (res, ta ++ tb)
  | .printVal tag body =>
    match evalCBN env body with
    | (.err e, tb) => (.err e, tb)
    | (.val v, tb) => (.val v, tb ++ [tag])

def constFold : Expr → Expr
  | .lit n => .lit n
  | .var id => .var id
  | .add a b =>
    match constFold a, constFold b with
    | .lit x, .lit y => .lit (x + y)
    | fa, fb => .add fa fb
  | .div a b =>
    match constFold a, constFold b with
    | .lit x, .lit y => if y == 0 then .div (.lit x) (.lit y) else .lit (Int.fdiv x y)
    | fa, fb => .div fa fb
  | .mod a b =>
    match constFold a, constFold b with
    | .lit x, .lit y => if y ≤ 0 then .mod (.lit x) (.lit y) else .lit (Int.fmod x y)
    | fa, fb => .mod fa fb
  | .ifThenElse c t f =>
    match constFold c with
    | .lit x => if x != 0 then constFold t else constFold f
    | fc => .ifThenElse fc (constFold t) (constFold f)
  | .andSC a b =>
    match constFold a with
    | .lit 0 => .lit 0
    | fa => .andSC fa (constFold b)
  | .orSC a b =>
    match constFold a with
    | .lit x => if x != 0 then .lit 1 else constFold b
    | fa => .orSC fa (constFold b)
  | .impliesSC a b =>
    match constFold a with
    | .lit 0 => .lit 1
    | fa => .impliesSC fa (constFold b)
  | .printVal tag body => .printVal tag (constFold body)

theorem constFold_sound (env : Env) (e : Expr) :
    evalCBN env (constFold e) = evalCBN env e := by
  induction e with
  | lit n => rfl
  | var id => rfl
  | add a b iha ihb =>
    simp only [constFold]
    cases hfa : constFold a with
    | lit x =>
      cases hfb : constFold b with
      | lit y =>
        have ha : evalCBN env a = (.val x, []) := by simpa [hfa, evalCBN] using iha.symm
        have hb : evalCBN env b = (.val y, []) := by simpa [hfb, evalCBN] using ihb.symm
        simp [evalCBN, ha, hb]
      | _ =>
        have h : evalCBN env (.add (constFold a) (constFold b)) = evalCBN env (.add a b) := by
          simp [evalCBN, iha, ihb]
        simpa [hfa, hfb] using h
    | _ =>
      have h : evalCBN env (.add (constFold a) (constFold b)) = evalCBN env (.add a b) := by
        simp [evalCBN, iha, ihb]
      simpa [hfa] using h
  | div a b iha ihb =>
    simp only [constFold]
    cases hfa : constFold a with
    | lit x =>
      cases hfb : constFold b with
      | lit y =>
        have ha : evalCBN env a = (.val x, []) := by simpa [hfa, evalCBN] using iha.symm
        have hb : evalCBN env b = (.val y, []) := by simpa [hfb, evalCBN] using ihb.symm
        by_cases hy : y == 0
        · simp [hy, evalCBN, ha, hb]
        · simp [hy, evalCBN, ha, hb]
      | _ =>
        have h : evalCBN env (.div (constFold a) (constFold b)) = evalCBN env (.div a b) := by
          simp [evalCBN, iha, ihb]
        simpa [hfa, hfb] using h
    | _ =>
      have h : evalCBN env (.div (constFold a) (constFold b)) = evalCBN env (.div a b) := by
        simp [evalCBN, iha, ihb]
      simpa [hfa] using h
  | mod a b iha ihb =>
    simp only [constFold]
    cases hfa : constFold a with
    | lit x =>
      cases hfb : constFold b with
      | lit y =>
        have ha : evalCBN env a = (.val x, []) := by simpa [hfa, evalCBN] using iha.symm
        have hb : evalCBN env b = (.val y, []) := by simpa [hfb, evalCBN] using ihb.symm
        by_cases hy : y ≤ 0
        · simp [hy, evalCBN, ha, hb]
        · simp [hy, evalCBN, ha, hb]
      | _ =>
        have h : evalCBN env (.mod (constFold a) (constFold b)) = evalCBN env (.mod a b) := by
          simp [evalCBN, iha, ihb]
        simpa [hfa, hfb] using h
    | _ =>
      have h : evalCBN env (.mod (constFold a) (constFold b)) = evalCBN env (.mod a b) := by
        simp [evalCBN, iha, ihb]
      simpa [hfa] using h
  | ifThenElse c t f ihc iht ihf =>
    simp only [constFold]
    cases hfc : constFold c with
    | lit x =>
      have hc : evalCBN env c = (.val x, []) := by simpa [hfc, evalCBN] using ihc.symm
      by_cases hx : x != 0
      · simp [hx, evalCBN, hc, iht]
      · simp [hx, evalCBN, hc, ihf]
    | _ =>
      have h : evalCBN env (.ifThenElse (constFold c) (constFold t) (constFold f)) =
          evalCBN env (.ifThenElse c t f) := by
        simp [evalCBN, ihc, iht, ihf]
      simpa [hfc] using h
  | andSC a b iha ihb =>
    simp only [constFold]
    cases hfa : constFold a with
    | lit x =>
      have ha : evalCBN env a = (.val x, []) := by simpa [hfa, evalCBN] using iha.symm
      by_cases hx : x = 0
      · subst hx; simp [evalCBN, ha]
      · simp [evalCBN, ha, ihb, hx]
    | _ =>
      have h : evalCBN env (.andSC (constFold a) (constFold b)) = evalCBN env (.andSC a b) := by
        simp [evalCBN, iha, ihb]
      simpa [hfa] using h
  | orSC a b iha ihb =>
    simp only [constFold]
    cases hfa : constFold a with
    | lit x =>
      have ha : evalCBN env a = (.val x, []) := by simpa [hfa, evalCBN] using iha.symm
      by_cases hx : x = 0
      · subst hx; simp [evalCBN, ha, ihb]
      · simp [evalCBN, ha, hx]
    | _ =>
      have h : evalCBN env (.orSC (constFold a) (constFold b)) = evalCBN env (.orSC a b) := by
        simp [evalCBN, iha, ihb]
      simpa [hfa] using h
  | impliesSC a b iha ihb =>
    simp only [constFold]
    cases hfa : constFold a with
    | lit x =>
      have ha : evalCBN env a = (.val x, []) := by simpa [hfa, evalCBN] using iha.symm
      by_cases hx : x = 0
      · subst hx; simp [evalCBN, ha]
      · simp [evalCBN, ha, ihb, hx]
    | _ =>
      have h : evalCBN env (.impliesSC (constFold a) (constFold b)) =
          evalCBN env (.impliesSC a b) := by
        simp [evalCBN, iha, ihb]
      simpa [hfa] using h
  | printVal tag body ih =>
    simp [constFold, evalCBN, ih]

theorem short_circuit_and_false (env : Env) (bad : Expr) :
    evalCBN env (.andSC (.lit 0) bad) = (.val 0, []) := rfl

theorem short_circuit_or_true (env : Env) (bad : Expr) :
    evalCBN env (.orSC (.lit 1) bad) = (.val 1, []) := rfl

theorem short_circuit_implies_false (env : Env) (bad : Expr) :
    evalCBN env (.impliesSC (.lit 0) bad) = (.val 1, []) := rfl

theorem if_dead_branch_silent (env : Env) (ok bad : Expr) :
    evalCBN env (.ifThenElse (.lit 1) ok bad) = evalCBN env ok := by
  simp [evalCBN]

def isPure : Expr → Bool
  | .lit _ => true
  | .var _ => true
  | .add a b => isPure a && isPure b
  | .div a b => isPure a && isPure b
  | .mod a b => isPure a && isPure b
  | .ifThenElse c t f => isPure c && isPure t && isPure f
  | .andSC a b => isPure a && isPure b
  | .orSC a b => isPure a && isPure b
  | .impliesSC a b => isPure a && isPure b
  | .printVal _ _ => false

theorem pure_expr_emits_no_prints (env : Env) (e : Expr) (hp : isPure e = true) :
    (evalCBN env e).2 = [] := by
  induction e with
  | lit n => rfl
  | var id => rfl
  | add a b iha ihb =>
    simp only [isPure, Bool.and_eq_true] at hp
    simp only [evalCBN]
    have ha := iha hp.1
    have hb := ihb hp.2
    cases h1 : evalCBN env a with
    | mk o1 t1 =>
      have ht1 : t1 = [] := by simpa [h1] using ha
      subst ht1
      cases o1 with
      | err _ => rfl
      | val _ =>
        cases h2 : evalCBN env b with
        | mk o2 t2 =>
          have ht2 : t2 = [] := by simpa [h2] using hb
          subst ht2
          cases o2 <;> rfl
  | div a b iha ihb =>
    simp only [isPure, Bool.and_eq_true] at hp
    simp only [evalCBN]
    have ha := iha hp.1
    have hb := ihb hp.2
    cases h1 : evalCBN env a with
    | mk o1 t1 =>
      have ht1 : t1 = [] := by simpa [h1] using ha
      subst ht1
      cases o1 with
      | err _ => rfl
      | val _ =>
        cases h2 : evalCBN env b with
        | mk o2 t2 =>
          have ht2 : t2 = [] := by simpa [h2] using hb
          subst ht2
          cases o2 with
          | err _ => rfl
          | val vb => by_cases hz : vb == 0 <;> simp [hz]
  | mod a b iha ihb =>
    simp only [isPure, Bool.and_eq_true] at hp
    simp only [evalCBN]
    have ha := iha hp.1
    have hb := ihb hp.2
    cases h1 : evalCBN env a with
    | mk o1 t1 =>
      have ht1 : t1 = [] := by simpa [h1] using ha
      subst ht1
      cases o1 with
      | err _ => rfl
      | val _ =>
        cases h2 : evalCBN env b with
        | mk o2 t2 =>
          have ht2 : t2 = [] := by simpa [h2] using hb
          subst ht2
          cases o2 with
          | err _ => rfl
          | val vb => by_cases hz : vb ≤ 0 <;> simp [hz]
  | ifThenElse c t f ihc iht ihf =>
    simp only [isPure, Bool.and_eq_true] at hp
    simp only [evalCBN]
    have hc := ihc hp.1.1
    have ht := iht hp.1.2
    have hf := ihf hp.2
    cases h1 : evalCBN env c with
    | mk o1 t1 =>
      have ht1 : t1 = [] := by simpa [h1] using hc
      subst ht1
      cases o1 with
      | err _ => rfl
      | val vc =>
        by_cases hnz : vc != 0
        · simpa [hnz] using ht
        · simpa [hnz] using hf
  | andSC a b iha ihb =>
    simp only [isPure, Bool.and_eq_true] at hp
    simp only [evalCBN]
    have ha := iha hp.1
    have hb := ihb hp.2
    cases h1 : evalCBN env a with
    | mk o1 t1 =>
      have ht1 : t1 = [] := by simpa [h1] using ha
      subst ht1
      cases o1 with
      | err _ => rfl
      | val va =>
        by_cases h0 : va = 0
        · subst h0; simp
        · simp [hb]
  | orSC a b iha ihb =>
    simp only [isPure, Bool.and_eq_true] at hp
    simp only [evalCBN]
    have ha := iha hp.1
    have hb := ihb hp.2
    cases h1 : evalCBN env a with
    | mk o1 t1 =>
      have ht1 : t1 = [] := by simpa [h1] using ha
      subst ht1
      cases o1 with
      | err _ => rfl
      | val va =>
        cases va with
        | ofNat n =>
          cases n with
          | zero => simpa using hb
          | succ _ => rfl
        | negSucc _ => rfl
  | impliesSC a b iha ihb =>
    simp only [isPure, Bool.and_eq_true] at hp
    simp only [evalCBN]
    have ha := iha hp.1
    have hb := ihb hp.2
    cases h1 : evalCBN env a with
    | mk o1 t1 =>
      have ht1 : t1 = [] := by simpa [h1] using ha
      subst ht1
      cases o1 with
      | err _ => rfl
      | val va =>
        by_cases h0 : va = 0
        · subst h0; simp
        · simp [hb]
  | printVal _ _ => simp [isPure] at hp

def evalReadOrder (args : Nat → Result) : List Nat → Result
  | [] => (.val 0, [])
  | i :: rest =>
    match args i with
    | (.err e, t) => (.err e, t)
    | (.val _, t) =>
      let (r, tr) := evalReadOrder args rest
      (r, t ++ tr)

def isStrictlyIncreasing : List Nat → Bool
  | [] => true
  | [_] => true
  | a :: b :: rest => (a < b) && isStrictlyIncreasing (b :: rest)

def insertAsc (x : Nat) : List Nat → List Nat
  | [] => [x]
  | h :: t => if x < h then x :: h :: t else if x = h then h :: t else h :: insertAsc x t

def sortUnique : List Nat → List Nat
  | [] => []
  | h :: t => insertAsc h (sortUnique t)

theorem sortUnique_of_strictly_increasing (xs : List Nat)
    (hInc : isStrictlyIncreasing xs = true) :
    sortUnique xs = xs := by
  induction xs with
  | nil => rfl
  | cons a rest ih =>
    cases rest with
    | nil => rfl
    | cons b tail =>
      have ⟨hLt, hTailInc⟩ : a < b ∧ isStrictlyIncreasing (b :: tail) = true := by
        simpa [isStrictlyIncreasing, Bool.and_eq_true, decide_eq_true_eq] using hInc
      have hRestEq : sortUnique (b :: tail) = b :: tail := ih hTailInc
      change insertAsc a (sortUnique (b :: tail)) = a :: b :: tail
      rw [hRestEq]
      simp [insertAsc, hLt]

theorem lenient_strict_equiv_cbn (args : Nat → Result) (readOrder : List Nat)
    (hInc : isStrictlyIncreasing readOrder = true) :
    evalReadOrder args (sortUnique readOrder) = evalReadOrder args readOrder := by
  rw [sortUnique_of_strictly_increasing readOrder hInc]

end TlcRs.EvalSemantics
