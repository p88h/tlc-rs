---- MODULE LazyArgCache ----
EXTENDS Naturals, TLC
VARIABLE x
ASSUME TLCSet(1, 0)
Tick(v) == CHOOSE w \in {IF v = v THEN TLCGet(1) ELSE 0} : TLCSet(1, TLCGet(1) + 1)
Op(f, k) == f[(k % 3) + 1] > 0 /\ k = k
Init == x = 0
Next == x' = (x + 1) % 3
Inv == x < 2
AC == Op(<<1, 2, 3>>, Tick(x'))
====
