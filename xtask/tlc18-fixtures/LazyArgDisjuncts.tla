---- MODULE LazyArgDisjuncts ----
EXTENDS Naturals, TLC
VARIABLES x, y
Bump == TLCSet(1, TLCGet(1) + 1)
A(a) == \/ x' = 1 /\ y' = a
        \/ x' = 2 /\ y' = a
        \/ y' = a /\ x' = a
Init == x = 0 /\ y = 0 /\ TLCSet(1, 0)
Next == x = 0 /\ A(IF Bump THEN TLCGet(1) ELSE 0)
Inv == x = 0 \/ TLCGet(1) < 9
====
