---- MODULE LazyArgOuterParam ----
EXTENDS Naturals, TLC
VARIABLE x
Op(p) == LET F(a) == <<p, a>> IN F(IF TLCSet(1, 10) THEN 1 ELSE 1)
Init == x = 0
Next == x = 0 /\ TLCSet(1, 0) /\ x' = 1 + Op(TLCGet(1))[1]
Inv == x \in {0, 11}
====
