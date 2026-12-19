namespace TlcRs.LayoutFp

inductive FiniteType where
  | bool : FiniteType
  | intRange (lo : Int) (hi : Int) : FiniteType
  | enum (size : Nat) : FiniteType
  | subset (size : Nat) : FiniteType
  | seq (cap : Nat) : FiniteType
  | union : FiniteType → FiniteType → FiniteType
deriving Repr

inductive Val where
  | b (v : Bool) : Val
  | i (v : Int) : Val
  | e (idx : Nat) : Val
  | s (mask : Nat) : Val
  | q (elems : List Nat) : Val
  | uLeft (v : Val) : Val
  | uRight (v : Val) : Val
deriving DecidableEq, Repr

def padZeros (k : Nat) (xs : List Nat) : List Nat :=
  xs ++ List.replicate (k - xs.length) 0

def encode (ty : FiniteType) (v : Val) : Option (List Nat) :=
  match ty, v with
  | .bool, .b flag => some [if flag then 1 else 0]
  | .intRange lo hi, .i n =>
    if lo ≤ n ∧ n ≤ hi then some [(n - lo).toNat] else none
  | .enum sz, .e idx =>
    if idx < sz then some [idx] else none
  | .subset sz, .s mask =>
    if mask < 2 ^ sz then some [mask] else none
  | .seq cap, .q elems =>
    if elems.length ≤ cap then some (elems.length :: padZeros cap elems) else none
  | .union t1 _, .uLeft x =>
    (encode t1 x).map (fun slots => 0 :: slots)
  | .union _ t2, .uRight x =>
    (encode t2 x).map (fun slots => 1 :: slots)
  | _, _ => none

def decode (ty : FiniteType) (slots : List Nat) : Option Val :=
  match ty, slots with
  | .bool, [0] => some (.b false)
  | .bool, [1] => some (.b true)
  | .intRange lo hi, [off] =>
    let n : Int := lo + off
    if lo ≤ n ∧ n ≤ hi then some (.i n) else none
  | .enum sz, [idx] =>
    if idx < sz then some (.e idx) else none
  | .subset sz, [mask] =>
    if mask < 2 ^ sz then some (.s mask) else none
  | .seq cap, len :: rest =>
    if len ≤ cap ∧ rest.length == cap then some (.q (rest.take len)) else none
  | .union t1 _, 0 :: rest =>
    (decode t1 rest).map Val.uLeft
  | .union _ t2, 1 :: rest =>
    (decode t2 rest).map Val.uRight
  | _, _ => none

theorem decode_encode_bool (flag : Bool) :
    (encode .bool (.b flag)).bind (decode .bool) = some (.b flag) := by
  cases flag <;> rfl

theorem decode_encode_intRange (lo hi n : Int) (hLo : lo ≤ n) (hHi : n ≤ hi) :
    (encode (.intRange lo hi) (.i n)).bind (decode (.intRange lo hi)) = some (.i n) := by
  simp [encode, decode, hLo, hHi]
  omega

theorem decode_encode_enum (sz idx : Nat) (h : idx < sz) :
    (encode (.enum sz) (.e idx)).bind (decode (.enum sz)) = some (.e idx) := by
  simp [encode, decode, h]

theorem decode_encode_subset (sz mask : Nat) (h : mask < 2 ^ sz) :
    (encode (.subset sz) (.s mask)).bind (decode (.subset sz)) = some (.s mask) := by
  simp [encode, decode, h]

theorem decode_encode_seq (cap : Nat) (elems : List Nat) (hLen : elems.length ≤ cap) :
    (encode (.seq cap) (.q elems)).bind (decode (.seq cap)) = some (.q elems) := by
  have hPadLen : (padZeros cap elems).length = cap := by
    unfold padZeros
    simp [List.length_append, List.length_replicate]
    omega
  have hTake : (padZeros cap elems).take elems.length = elems := by
    unfold padZeros
    simp
  simp [encode, decode, hLen, hPadLen, hTake]

theorem decode_encode_union_left (t1 t2 : FiniteType) (x : Val)
    (h : (encode t1 x).bind (decode t1) = some x) :
    (encode (.union t1 t2) (.uLeft x)).bind (decode (.union t1 t2)) = some (.uLeft x) := by
  cases he : encode t1 x with
  | none => simp [he] at h
  | some slots =>
    have hd : decode t1 slots = some x := by simpa [he] using h
    simp [encode, decode, he, hd]

theorem decode_encode_union_right (t1 t2 : FiniteType) (x : Val)
    (h : (encode t2 x).bind (decode t2) = some x) :
    (encode (.union t1 t2) (.uRight x)).bind (decode (.union t1 t2)) = some (.uRight x) := by
  cases he : encode t2 x with
  | none => simp [he] at h
  | some slots =>
    have hd : decode t2 slots = some x := by simpa [he] using h
    simp [encode, decode, he, hd]

theorem zero_pad_canonical_eq (ty : FiniteType) (v1 v2 : Val) (s1 s2 : List Nat)
    (hEq : v1 = v2) (h1 : encode ty v1 = some s1) (h2 : encode ty v2 = some s2) :
    s1 = s2 := by
  subst hEq
  rw [h1] at h2
  injection h2

inductive FpOp where
  | bytes (bs : List UInt8) : FpOp
  | dyn (idx : Nat) : FpOp
deriving Repr

def emitFp (dynBytes : Nat → List UInt8) : List FpOp → List UInt8
  | [] => []
  | .bytes bs :: rest => bs ++ emitFp dynBytes rest
  | .dyn i :: rest => dynBytes i ++ emitFp dynBytes rest

def mergeConstChunks : List FpOp → List FpOp
  | [] => []
  | .bytes a :: .bytes b :: rest => mergeConstChunks (.bytes (a ++ b) :: rest)
  | op :: rest => op :: mergeConstChunks rest
termination_by ops => ops.length

theorem fp_plan_chunk_merge_equiv (dynBytes : Nat → List UInt8) (ops : List FpOp) :
    emitFp dynBytes (mergeConstChunks ops) = emitFp dynBytes ops := by
  match ops with
  | [] => simp [mergeConstChunks]
  | [.dyn i] => simp [mergeConstChunks, emitFp]
  | [.bytes a] => simp [mergeConstChunks, emitFp]
  | .bytes a :: .bytes b :: rest =>
    rw [mergeConstChunks]
    have h := fp_plan_chunk_merge_equiv dynBytes (.bytes (a ++ b) :: rest)
    simpa [emitFp, List.append_assoc] using h
  | .bytes a :: .dyn j :: rest =>
    have h := fp_plan_chunk_merge_equiv dynBytes (.dyn j :: rest)
    simpa [mergeConstChunks, emitFp] using h
  | .dyn i :: op :: rest =>
    have h := fp_plan_chunk_merge_equiv dynBytes (op :: rest)
    simpa [mergeConstChunks, emitFp] using h
termination_by ops.length

end TlcRs.LayoutFp
