---- MODULE LazyArgSubstPass ----
EXTENDS Naturals, TLC
VARIABLE x
I == INSTANCE LazyArgSubV WITH z <- (x + TLCGet(1))
Init == x = 0 /\ TLCSet(1, 0)
Next == x = 0 /\ x' = 1 + I!G(IF TLCSet(1, 10) THEN 1 ELSE 1)[1]
Inv == x \in {0, 11}
====
